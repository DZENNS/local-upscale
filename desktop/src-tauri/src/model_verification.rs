//! An explicit read-only check of one model against its current catalog metadata.
//! The normal install discovery remains metadata-only. No network request, model
//! deserialization, setting mutation, or automatic re-download happens here.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::Path,
    sync::{atomic::Ordering, Arc, LazyLock},
};

use serde::Serialize;

use crate::{
    catalog::{self, safe_model_filename, verified_open_file},
    editing::EditModel,
    error::{AppError, AppResult},
    state::{lock, AppState},
    types::{CatalogManifest, ModelFile},
    verified_dir::{file_identity_of_file, VerifiedDirHandle},
};

// Model bundles can be several gigabytes. Limit explicit checks to a single
// hashing worker even across repeated IPC calls. The owned permit travels with
// the blocking task, so dropping its waiting IPC future does not release it early.
static CHECKS: LazyLock<Arc<tokio::sync::Semaphore>> =
    LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(1)));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Verified,
    Missing,
    Partial,
    Mismatch,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelVerification {
    pub model_id: String,
    pub status: VerificationStatus,
    pub total_files: usize,
    pub verified_files: usize,
    pub missing_files: usize,
    pub mismatched_files: usize,
    pub partial_files: usize,
}

impl ModelVerification {
    fn new(model_id: &str) -> Self {
        Self {
            model_id: model_id.into(),
            status: VerificationStatus::Unavailable,
            total_files: 0,
            verified_files: 0,
            missing_files: 0,
            mismatched_files: 0,
            partial_files: 0,
        }
    }

    fn finish(mut self) -> Self {
        self.status = if self.total_files == 0 {
            VerificationStatus::Unavailable
        } else if self.mismatched_files > 0 {
            VerificationStatus::Mismatch
        } else if self.verified_files == self.total_files {
            VerificationStatus::Verified
        } else if self.missing_files == self.total_files {
            VerificationStatus::Missing
        } else {
            VerificationStatus::Partial
        };
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExpectedFile {
    filename: String,
    size: u64,
    sha256: String,
}

impl From<&ModelFile> for ExpectedFile {
    fn from(file: &ModelFile) -> Self {
        Self {
            filename: file.filename.clone(),
            size: file.size_bytes,
            sha256: file.sha256.clone(),
        }
    }
}

struct Plan {
    model_id: String,
    family: Option<String>,
    // Repeated references to the same file within a bundle are counted once.
    files: Vec<ExpectedFile>,
}

impl Plan {
    fn new(
        model_id: &str,
        family: Option<&str>,
        files: Vec<ExpectedFile>,
        coming_soon: bool,
    ) -> AppResult<Self> {
        // Coming-soon catalog placeholders can have empty file names and sizes;
        // never interpret those as a real destination.
        if coming_soon || files.is_empty() {
            return Ok(Self {
                model_id: model_id.into(),
                family: family.map(str::to_owned),
                files: Vec::new(),
            });
        }
        if let Some(family) = family {
            safe_model_filename(family)?;
        }
        let mut unique = BTreeMap::<String, ExpectedFile>::new();
        let mut available = true;
        for mut file in files {
            safe_model_filename(&file.filename)?;
            file.sha256.make_ascii_lowercase();
            // No known digest means an entry cannot be called verified.
            if file.size == 0
                || file.sha256.len() != 64
                || !file.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                available = false;
            }
            if let Some(previous) = unique.get(&file.filename) {
                if previous != &file {
                    return Err(AppError::Validation(
                        "The model catalog contains conflicting file metadata.".into(),
                    ));
                }
            } else {
                unique.insert(file.filename.clone(), file);
            }
        }
        Ok(Self {
            model_id: model_id.into(),
            family: family.map(str::to_owned),
            files: if available {
                unique.into_values().collect()
            } else {
                Vec::new()
            },
        })
    }

    /// The catalog's installed_path is deliberately ignored: even if discovery
    /// elsewhere identifies a model, this check must stay in the model directory.
    fn from_catalog(
        catalog: &CatalogManifest,
        edit_models: &[EditModel],
        model_id: &str,
    ) -> AppResult<Self> {
        if let Some(model) = catalog
            .models
            .iter()
            .chain(&catalog.step_downloads)
            .find(|model| model.model_id == model_id)
        {
            return Self::new(
                model_id,
                None,
                vec![ExpectedFile {
                    filename: model.filename.clone(),
                    size: model.size_bytes,
                    sha256: model.sha256.clone(),
                }],
                model.is_coming_soon(),
            );
        }
        if let Some(model) = catalog::bundles(catalog).find(|model| model.model_id == model_id) {
            return Self::new(
                model_id,
                Some(&model.family),
                model.files.iter().map(ExpectedFile::from).collect(),
                model.is_coming_soon(),
            );
        }
        if let Some(model) = edit_models.iter().find(|model| model.model_id == model_id) {
            return Self::new(
                model_id,
                Some(&model.family),
                model.files.iter().map(ExpectedFile::from).collect(),
                model.is_coming_soon(),
            );
        }
        Err(AppError::Validation("Unknown model identifier.".into()))
    }
}

fn changed_during_check() -> AppError {
    AppError::Validation("The model files or folder changed during the check. Check again.".into())
}

fn ensure_model_folder_ready(state: &AppState, model_id: &str) -> AppResult<()> {
    if state.moving_models.load(Ordering::SeqCst) {
        return Err(AppError::Validation(
            "Wait for the model folder move to finish first.".into(),
        ));
    }
    if state.model_root_missing() {
        return Err(AppError::Validation(
            "The model folder is unavailable. Reconnect the drive, choose another folder, or reset to default.".into(),
        ));
    }
    if lock(&state.downloads)?.contains_key(model_id) {
        return Err(AppError::Validation(
            "Wait for this model download to finish before checking it.".into(),
        ));
    }
    Ok(())
}

pub async fn verify_model(state: Arc<AppState>, model_id: String) -> AppResult<ModelVerification> {
    let permit = CHECKS
        .clone()
        .acquire_owned()
        .await
        .map_err(|error| AppError::Config(format!("Model check task unavailable: {error}")))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        ensure_model_folder_ready(&state, &model_id)?;
        let root = state.model_root();
        let plan = {
            let catalog = lock(&state.catalog)?;
            Plan::from_catalog(&catalog, crate::editing::bundled_entries()?, &model_id)?
        };
        let report = verify_in(&plan, &root)?;
        // Optimistic, read-only check: no scheduler lock is held during hashing.
        // A subsequent download or directory move invalidates the report.
        ensure_model_folder_ready(&state, &model_id)?;
        if state.model_root() != root {
            return Err(changed_during_check());
        }
        Ok(report)
    })
    .await
    .map_err(|error| AppError::Config(format!("Model check task failed: {error}")))?
}

fn open_root(root: &Path) -> AppResult<Option<VerifiedDirHandle>> {
    // The chosen model folder itself can legitimately be a link to another local
    // volume (used by existing installs). Resolve that boundary once; subsequently
    // every bundle and file is opened relative to the verified directory handle.
    if !root.is_absolute() || !crate::grants::is_local_volume(root) {
        return Err(AppError::Validation(
            "The model folder must be an absolute local path.".into(),
        ));
    }
    match fs::canonicalize(root) {
        Ok(resolved) => Ok(Some(VerifiedDirHandle::open_existing(&resolved)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn verify_in(plan: &Plan, model_root: &Path) -> AppResult<ModelVerification> {
    let mut report = ModelVerification::new(&plan.model_id);
    report.total_files = plan.files.len();
    if report.total_files == 0 {
        return Ok(report.finish());
    }
    let Some(root) = open_root(model_root)? else {
        report.missing_files = report.total_files;
        return Ok(report.finish());
    };
    let bundle = match plan.family.as_deref() {
        Some(family) => match root.open_existing_subdir(family) {
            Ok(bundle) => Some(bundle),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                report.missing_files = report.total_files;
                return Ok(report.finish());
            }
            Err(error) => return Err(error.into()),
        },
        None => None,
    };
    let directory = bundle.as_ref().unwrap_or(&root);
    for file in &plan.files {
        // A linked partial is unsafe even when the final model exists. Do not
        // offer a repair operation if this component of the path is unsafe.
        let partial_path = crate::downloads::partial_path(Path::new(&file.filename));
        let partial_name = partial_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| AppError::Validation("Invalid partial file name.".into()))?;
        let has_partial = match directory.open_regular_file_ro(partial_name, false) {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        match directory.open_media_file_ro(&file.filename) {
            Ok(mut opened) => {
                let before = opened.metadata()?;
                let verified = verified_open_file(&mut opened, file.size, &file.sha256)?;
                ensure_file_unchanged(directory, &file.filename, &opened, &before)?;
                if verified {
                    report.verified_files += 1;
                } else {
                    report.mismatched_files += 1;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if has_partial {
                    report.partial_files += 1;
                } else {
                    report.missing_files += 1;
                }
            }
            // Links, invalid types, and inaccessible files are not a successful
            // verification or a missing file. In particular never hash a target
            // outside the pinned directory.
            Err(error) => return Err(error.into()),
        }
    }
    let current_root = open_root(model_root)?.ok_or_else(changed_during_check)?;
    if current_root.identity() != root.identity() {
        return Err(changed_during_check());
    }
    if let (Some(family), Some(bundle)) = (plan.family.as_deref(), bundle.as_ref()) {
        let current_bundle = current_root
            .open_existing_subdir(family)
            .map_err(|_| changed_during_check())?;
        if current_bundle.identity() != bundle.identity() {
            return Err(changed_during_check());
        }
    }
    Ok(report.finish())
}

fn ensure_file_unchanged(
    directory: &VerifiedDirHandle,
    name: &str,
    opened: &File,
    before: &fs::Metadata,
) -> AppResult<()> {
    let after = opened.metadata()?;
    let current = directory
        .open_media_file_ro(name)
        .map_err(|_| changed_during_check())?;
    let metadata = current.metadata()?;
    if file_identity_of_file(opened)? != file_identity_of_file(&current)?
        || before.len() != after.len()
        || after.len() != metadata.len()
        || before.modified().ok() != after.modified().ok()
        || after.modified().ok() != metadata.modified().ok()
    {
        return Err(changed_during_check());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::sha256_file, paths::AppPaths};
    use std::path::PathBuf;

    fn expected(name: &str, data: &[u8]) -> ExpectedFile {
        use sha2::{Digest, Sha256};
        let sha256 = Sha256::digest(data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        ExpectedFile {
            filename: name.into(),
            size: data.len() as u64,
            sha256,
        }
    }

    fn report(root: &Path, family: Option<&str>, files: Vec<ExpectedFile>) -> ModelVerification {
        verify_in(&Plan::new("test", family, files, false).unwrap(), root).unwrap()
    }

    #[test]
    fn model_verification_single_file_missing_partial_mismatch_and_verified() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = expected("model.pth", b"abcd");
        let path = root.join(&file.filename);
        let partial = crate::downloads::partial_path(&path);
        let check = || report(root, None, vec![file.clone()]);

        assert_eq!(check().status, VerificationStatus::Missing);
        fs::write(&partial, b"ab").unwrap();
        let r = check();
        assert_eq!(r.status, VerificationStatus::Partial);
        assert_eq!((r.total_files, r.partial_files), (1, 1));
        assert_eq!(fs::read(&partial).unwrap(), b"ab");

        // A full-size partial is never an installed model.
        fs::write(&partial, b"abcd").unwrap();
        assert_eq!(check().status, VerificationStatus::Partial);
        fs::write(&path, b"abc").unwrap();
        assert_eq!(check().status, VerificationStatus::Mismatch);
        fs::write(&path, b"wxyz").unwrap();
        let r = check();
        assert_eq!(r.status, VerificationStatus::Mismatch);
        assert_eq!(r.mismatched_files, 1);
        assert_eq!(fs::read(&path).unwrap(), b"wxyz");

        fs::write(&path, b"abcd").unwrap();
        let r = check();
        assert_eq!(r.status, VerificationStatus::Verified);
        assert_eq!(r.verified_files, 1);
        assert_eq!(sha256_file(&path).unwrap(), file.sha256);
        assert_eq!(fs::read(&partial).unwrap(), b"abcd");
    }

    #[test]
    fn model_verification_bundle_deduplicates_and_accepts_shared_hardlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = expected("shared.bin", b"shared");
        let b = expected("other.bin", b"other");
        let files = vec![a.clone(), a.clone(), b.clone()];
        let check = || report(root, Some("bundle"), files.clone());
        assert_eq!(check().status, VerificationStatus::Missing);
        assert!(!root.join("bundle").exists(), "no directory created");
        fs::create_dir(root.join("bundle")).unwrap();
        fs::create_dir(root.join("another")).unwrap();
        fs::write(root.join("another/shared.bin"), b"shared").unwrap();
        fs::hard_link(
            root.join("another/shared.bin"),
            root.join("bundle/shared.bin"),
        )
        .unwrap();
        let result = check();
        assert_eq!(result.status, VerificationStatus::Partial);
        assert_eq!(
            (
                result.total_files,
                result.verified_files,
                result.missing_files
            ),
            (2, 1, 1)
        );
        fs::write(root.join("bundle/other.bin"), b"other").unwrap();
        assert_eq!(check().status, VerificationStatus::Verified);
        fs::write(root.join("another/shared.bin"), b"broken").unwrap();
        let result = check();
        assert_eq!(result.status, VerificationStatus::Mismatch);
        assert_eq!((result.verified_files, result.mismatched_files), (1, 1));
    }

    #[test]
    fn model_verification_disallows_conflicting_or_unsafe_catalog_entries() {
        let a = expected("file", b"123");
        let b = expected("file", b"456");
        assert!(Plan::new("m", Some("bundle"), vec![a, b], false).is_err());
        assert!(Plan::new(
            "m",
            Some("../outside"),
            vec![expected("file", b"123")],
            false
        )
        .is_err());
        assert!(Plan::new("m", None, vec![expected("../outside", b"123")], false).is_err());
    }

    #[test]
    fn model_verification_missing_digest_or_coming_soon_unavailable_without_io() {
        let a = expected("model", b"a");
        let placeholder = Plan::new(
            "soon",
            None,
            vec![ExpectedFile {
                filename: String::new(),
                size: 0,
                sha256: String::new(),
            }],
            true,
        )
        .unwrap();
        assert!(placeholder.files.is_empty());
        let dir = tempfile::tempdir().unwrap();
        let missing_root = dir.path().join("not-created");
        for (mut file, soon) in [(a.clone(), true), (a, false)] {
            if !soon {
                file.sha256.clear();
            }
            let plan = Plan::new("m", None, vec![file], soon).unwrap();
            let r = verify_in(&plan, &missing_root).unwrap();
            assert_eq!(r.status, VerificationStatus::Unavailable);
            assert_eq!(r.total_files, 0);
        }
        assert!(!missing_root.exists());
    }

    #[cfg(unix)]
    #[test]
    fn model_verification_refuses_links_outside_bundle_but_accepts_linked_chosen_root() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("models");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("same.bin"), b"good").unwrap();
        let file = expected("same.bin", b"good");
        let single = Plan::new("test", None, vec![file.clone()], false).unwrap();
        let bundle = Plan::new("test", Some("bundle"), vec![file.clone()], false).unwrap();

        // Even a matching external digest is refused, rather than called verified.
        symlink(outside.join("same.bin"), root.join("same.bin")).unwrap();
        assert!(verify_in(&single, &root).is_err());
        fs::remove_file(root.join("same.bin")).unwrap();
        symlink(&outside, root.join("bundle")).unwrap();
        assert!(verify_in(&bundle, &root).is_err());
        fs::remove_file(root.join("bundle")).unwrap();

        symlink(
            outside.join("same.bin"),
            crate::downloads::partial_path(&root.join("same.bin")),
        )
        .unwrap();
        assert!(verify_in(&single, &root).is_err());
        assert_eq!(fs::read(outside.join("same.bin")).unwrap(), b"good");

        // Users may explicitly choose the linked model folder itself.
        let chosen = dir.path().join("chosen");
        symlink(&outside, &chosen).unwrap();
        assert_eq!(
            verify_in(&single, &chosen).unwrap().status,
            VerificationStatus::Verified
        );
    }

    #[test]
    fn model_verification_resolves_every_model_catalog_family() {
        let catalog = catalog::bundled_catalog().unwrap();
        let edits = crate::editing::bundled_entries().unwrap();
        for model in catalog.models.iter().chain(&catalog.step_downloads) {
            assert!(
                Plan::from_catalog(&catalog, edits, &model.model_id).is_ok(),
                "{}",
                model.model_id
            );
        }
        for model in catalog::bundles(&catalog) {
            assert!(
                Plan::from_catalog(&catalog, edits, &model.model_id).is_ok(),
                "{}",
                model.model_id
            );
        }
        for model in edits {
            let plan = Plan::from_catalog(&catalog, edits, &model.model_id).unwrap();
            assert_eq!(plan.family.as_deref(), Some(model.family.as_str()));
        }
        assert!(Plan::from_catalog(&catalog, edits, "../anything").is_err());
    }

    #[test]
    fn model_verification_worker_check_uses_active_catalog_but_does_not_change_settings() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(AppState::from_paths(AppPaths::under(dir.path())).unwrap());
        let root: PathBuf = state.model_root();
        assert!(root.starts_with(dir.path()));
        fs::create_dir_all(&root).unwrap();
        let file = expected("small-model.pth", b"abcde");
        fs::write(root.join(&file.filename), b"abcde").unwrap();
        let model_id = {
            let mut catalog = lock(&state.catalog).unwrap();
            let model = &mut catalog.models[0];
            model.filename = file.filename.clone();
            model.size_bytes = file.size;
            model.sha256 = file.sha256.clone();
            model.availability.clear();
            model.installed_path = Some("/not/the/model/folder".into());
            model.model_id.clone()
        };
        let settings_before = serde_json::to_value(&*lock(&state.settings).unwrap()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime
            .block_on(verify_model(state.clone(), model_id.clone()))
            .unwrap();
        assert_eq!(result.status, VerificationStatus::Verified);
        let serialized = serde_json::to_value(&result).unwrap();
        assert_eq!(serialized["model_id"], model_id);
        assert_eq!(serialized["status"], "verified");
        assert_eq!(serialized["total_files"], 1);
        assert_eq!(serialized["verified_files"], 1);
        assert_eq!(
            serde_json::to_value(&*lock(&state.settings).unwrap()).unwrap(),
            settings_before
        );
        assert!(lock(&state.downloads).unwrap().is_empty());
    }
}
