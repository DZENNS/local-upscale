//! The independent Studio edition offers a small, deliberately selected model set.
//! Keep the complete catalog and user data on disk: Advanced reverses the filter, and
//! already-admitted jobs and their history retain the exact model originally chosen.
use crate::{
    error::{AppError, AppResult},
    state::{lock, AppState},
    types::{CatalogManifest, FixStageSelection, StartBatchInput, StepStageSelection, UiSettings},
};

pub(crate) const DEFAULT_PHOTO_MODEL: &str = "localsr_best_x4_v1";
const PULSE_FAST: &str = "localsr_quick_x4_v1";
const LIVE_VIDEO: &str = "localsr_live_x2_v1";
const RECOVER: &str = "seedvr2_recover_3b_q4";
const REFLECTION: &str = "windowseat_q2";
const PRIMARY: &[&str] = &[
    DEFAULT_PHOTO_MODEL,
    PULSE_FAST,
    "hat_l_x4_imagenet",
    "winky_v2_fast_x4",
    "winky_v2_detailed_x4",
];
const RESTORE: &[&str] = &[
    "fbcnn_color",
    "scunet_color_real_psnr",
    "nafnet_gopro_deblur",
    "cidnet_lowlight",
    "localsr_faces_x1",
    "migan",
];
const FIXES: &[&str] = &["jpeg", "noise", "blur"];
const PHOTO_STEPS: &[&str] = &[
    "repair",
    "dereflect",
    "lowlight",
    "faces",
    "dehalo",
    "sharpen",
    "grain",
];
const VIDEO_STEPS: &[&str] = &[
    "dehalo",
    "sharpen",
    "temporal_denoise",
    "deflicker",
    "stabilise",
];
const ADVANCED_REQUIRED: &str = "This model or feature is available in Advanced mode. Turn on the full model library in Studio settings.";

#[derive(Clone, Copy)]
pub(crate) struct ModelPolicy {
    compact: bool,
}

impl ModelPolicy {
    pub(crate) fn for_settings(settings: &UiSettings) -> Self {
        Self {
            compact: crate::studio_build() && !settings.studio_advanced_models.unwrap_or(false),
        }
    }
    pub(crate) fn for_state(state: &AppState) -> AppResult<Self> {
        Ok(Self::for_settings(&*lock(&state.settings)?))
    }
    pub(crate) fn compact(self) -> bool {
        self.compact
    }
    pub(crate) fn require_advanced(self) -> AppResult<()> {
        if self.compact {
            Err(AppError::coded(
                "errors.host.studioAdvancedRequired",
                ADVANCED_REQUIRED,
            ))
        } else {
            Ok(())
        }
    }
    pub(crate) fn allows_model(self, id: &str) -> bool {
        !self.compact
            || PRIMARY.contains(&id)
            || RESTORE.contains(&id)
            || matches!(
                id,
                RECOVER | LIVE_VIDEO | REFLECTION | "face_landmarker_bundle" | "frame_by_frame"
            )
    }
    pub(crate) fn require_model(self, id: &str) -> AppResult<()> {
        if self.allows_model(id) {
            Ok(())
        } else {
            self.require_advanced()
        }
    }
    /// A compact automatic preset must never choose the measured slow fidelity model,
    /// either Winky variant, Recover, or a heavy temporal engine.
    fn allows_preset_pin(self, id: &str) -> bool {
        !self.compact
            || matches!(
                id,
                PULSE_FAST
                    | DEFAULT_PHOTO_MODEL
                    | "fbcnn_color"
                    | "scunet_color_real_psnr"
                    | "nafnet_gopro_deblur"
                    | "frame_by_frame"
            )
    }
    pub(crate) fn filter_catalog(self, mut catalog: CatalogManifest) -> CatalogManifest {
        if self.compact {
            catalog
                .models
                .retain(|m| !m.is_coming_soon() && self.allows_model(&m.model_id));
            for m in &mut catalog.models {
                if !self.allows_preset_pin(&m.model_id) {
                    m.preset_eligible = false;
                }
            }
            catalog
                .photo_models
                .retain(|m| !m.is_coming_soon() && m.model_id == RECOVER);
            catalog
                .video_models
                .retain(|m| !m.is_coming_soon() && m.model_id == LIVE_VIDEO);
            catalog.interpolation_models.clear();
            catalog.audio_models.clear();
            catalog
                .step_downloads
                .retain(|m| !m.is_coming_soon() && m.model_id == "face_landmarker_bundle");
        }
        catalog
    }
    pub(crate) fn catalog(self, state: &AppState) -> AppResult<CatalogManifest> {
        Ok(self.filter_catalog(lock(&state.catalog)?.clone()))
    }
    pub(crate) fn filter_edit_entries(self, entries: &mut Vec<crate::editing::EditModel>) {
        if self.compact {
            entries.retain(|m| !m.is_coming_soon() && m.model_id == REFLECTION);
        }
    }
    fn allows_fix(self, selection: &FixStageSelection) -> bool {
        !self.compact
            || (FIXES.contains(&selection.fix.as_str())
                && (selection.model_id.is_empty() || self.allows_model(&selection.model_id)))
    }
    fn allows_step(self, selection: &StepStageSelection, video: bool) -> bool {
        !self.compact
            || ((if video { VIDEO_STEPS } else { PHOTO_STEPS }).contains(&selection.step.as_str())
                && selection
                    .chosen_model()
                    .is_none_or(|id| self.allows_model(id)))
    }
    fn frame_model(self, id: &str, restoring: bool) -> bool {
        !self.compact
            || id.is_empty()
            || if restoring {
                RESTORE.contains(&id)
            } else {
                matches!(id, PULSE_FAST | DEFAULT_PHOTO_MODEL)
            }
    }
    fn photo_primary(self, id: &str, restoring: bool) -> bool {
        !self.compact
            || id.is_empty()
            || if restoring {
                RESTORE.contains(&id)
            } else {
                PRIMARY.contains(&id) || id == RECOVER
            }
    }
    /// Migrate active selections only. Do not remove any downloaded models, custom model
    /// records, existing per-file configurations, recipes/pins, or queued/result history.
    pub(crate) fn normalize_settings(self, settings: &mut UiSettings) {
        if !self.compact {
            return;
        }
        if !matches!(settings.task.as_str(), "upscale" | "denoise" | "video") {
            settings.task = "upscale".into();
        }
        let video = settings.task == "video";
        let restoring = settings.task == "denoise" || (video && settings.video_task == "denoise");
        settings.fix_stages.retain(|stage| self.allows_fix(stage));
        settings
            .step_stages
            .retain(|stage| self.allows_step(stage, video));
        settings
            .fixes
            .retain(|fix| FIXES.contains(&fix.as_str()) || (!video && fix == "faces"));
        if !matches!(
            settings.selected_video_model_id.as_str(),
            "frame_by_frame" | LIVE_VIDEO
        ) || !settings.live_video
            || restoring
        {
            settings.selected_video_model_id = "frame_by_frame".into();
        }
        let model = settings.selected_model_id.as_str();
        if restoring {
            let last = settings
                .fix_stages
                .last()
                .map(|stage| stage.model_id.clone())
                .unwrap_or_default();
            // Do not turn a repair on by guessing a replacement for a removed model.
            if settings.selected_model_id != last {
                settings.selected_model_id = last;
                settings.primary_params = None;
            }
        } else if (video && !self.frame_model(model, false))
            || (!video && !self.photo_primary(model, false))
            || model.is_empty()
            || (model == RECOVER && !settings.photo_recover)
        {
            settings.selected_model_id = if video {
                PULSE_FAST
            } else {
                DEFAULT_PHOTO_MODEL
            }
            .into();
            settings.quality = if video { "quick" } else { "best" }.into();
            settings.primary_params = None;
        } else if matches!(
            model,
            RECOVER | "hat_l_x4_imagenet" | "winky_v2_fast_x4" | "winky_v2_detailed_x4"
        ) {
            settings.quality = "custom".into();
        }
        if !matches!(settings.content.as_str(), "photo" | "film") {
            settings.content = if video { "film" } else { "photo" }.into();
        }
        settings.video_interpolation = "off".into();
        settings.video_slow_motion = false;
        settings.video_clean_audio = false;
        // Suggestions, auto recipes and generative alternatives depend on the full catalog;
        // compact mode is manual and cannot silently turn on a marked repair or hidden model.
        settings.suggestions = false;
        settings.auto_recipe_on_open = false;
        settings.photo_flash = false;
        settings.expand = false;
    }
    pub(crate) fn filter_settings_view(self, settings: &mut UiSettings) {
        if self.compact {
            settings
                .preset_pins
                .retain(|_, id| self.allows_preset_pin(id));
            settings.recipe_pins.clear();
            settings.recipe_recent.clear();
        }
    }
    pub(crate) fn preserve_hidden_pins(self, previous: &UiSettings, incoming: &mut UiSettings) {
        if self.compact {
            incoming.recipe_pins.clone_from(&previous.recipe_pins);
            incoming.recipe_recent.clone_from(&previous.recipe_recent);
            for (slot, id) in &previous.preset_pins {
                if !self.allows_preset_pin(id) {
                    incoming
                        .preset_pins
                        .entry(slot.clone())
                        .or_insert_with(|| id.clone());
                }
            }
        }
    }
    /// Reject explicit hidden work; never replace the requested model on Start/Retry/Trial.
    pub(crate) fn validate_batch(self, input: &StartBatchInput) -> AppResult<()> {
        if !self.compact {
            return Ok(());
        }
        let video = input.task == "video";
        let restoring = input.task == "denoise" || (video && input.video_task == "denoise");
        let model_ok = if video {
            self.frame_model(&input.model_id, restoring)
        } else {
            self.photo_primary(&input.model_id, restoring)
        };
        let valid = matches!(input.task.as_str(), "upscale" | "denoise" | "video")
            && model_ok
            && (!video
                || (matches!(input.video_model_id.as_str(), "frame_by_frame" | LIVE_VIDEO)
                    && !input.video_clean_audio
                    && !input.video_slow_motion
                    && input.video_interpolation == "off"))
            && input.fix_stages.iter().all(|s| self.allows_fix(s))
            && input.step_stages.iter().all(|s| self.allows_step(s, video));
        if valid {
            Ok(())
        } else {
            self.require_advanced()
        }
    }
    pub(crate) fn validate_settings_choices(self, settings: &UiSettings) -> AppResult<()> {
        if !self.compact {
            return Ok(());
        }
        let video = settings.task == "video";
        let restoring = settings.task == "denoise" || (video && settings.video_task == "denoise");
        // Changing the active media kind can leave the other mode's *allowed* photo model
        // selected for an instant; normalize that dormant choice, but never accept a hidden ID.
        let model_ok = self.photo_primary(&settings.selected_model_id, restoring)
            || self.photo_primary(&settings.selected_model_id, !restoring);
        if matches!(settings.task.as_str(), "" | "upscale" | "denoise" | "video")
            && model_ok
            && (!video
                || matches!(
                    settings.selected_video_model_id.as_str(),
                    "" | "frame_by_frame" | LIVE_VIDEO
                ))
            && settings.fix_stages.iter().all(|s| self.allows_fix(s))
            && settings
                .step_stages
                .iter()
                .all(|s| self.allows_step(s, video) || self.allows_step(s, !video))
        {
            Ok(())
        } else {
            self.require_advanced()
        }
    }
    pub(crate) fn check_memory(self, input: &StartBatchInput, total_bytes: u64) -> AppResult<()> {
        if self.compact
            && total_bytes != 0
            && total_bytes < 16 * (1_u64 << 30)
            && (input.model_id == RECOVER
                || input
                    .step_stages
                    .iter()
                    .any(|s| matches!(s.step.as_str(), "dereflect" | "lowlight")))
        {
            return Err(AppError::coded("errors.host.studioHeavyMemory", "Recover Q4, Reflections and Low light require at least 16 GB of unified memory on this Mac."));
        }
        Ok(())
    }
    pub(crate) fn check_live_size(
        self,
        input: &StartBatchInput,
        width: u32,
        height: u32,
    ) -> AppResult<()> {
        if self.compact
            && input.video_model_id == LIVE_VIDEO
            && input.task == "video"
            && (width.max(height) > 1280 || width.min(height) > 720)
        {
            return Err(AppError::coded("errors.host.studioLiveSize", "Live ×2 works only on videos up to 1280×720. Use Frame by frame for larger videos."));
        }
        Ok(())
    }
    /// A retry is a new admission. Unknown legacy checkpoint IDs are not silently assumed
    /// curated. Already queued jobs are not reinterpreted when the library toggles.
    pub(crate) fn validate_retry(self, request: &serde_json::Value) -> AppResult<()> {
        if !self.compact {
            return Ok(());
        }
        let data = &request["data"];
        let video = request["type"] == "video_job_request";
        let restoring = crate::results::request_kind(request) == "restore"
            || (video && data["output_scale"].as_u64() == Some(1));
        if request["type"] == "edit_job_request" {
            return self.require_advanced();
        }
        let (id, _) = crate::results::request_model(request);
        if id.is_empty()
            && data["model_path"]
                .as_str()
                .is_some_and(|path| !path.is_empty())
        {
            return self.require_advanced();
        }
        let primary_ok = if video {
            id == LIVE_VIDEO || self.frame_model(&id, restoring) || RESTORE.contains(&id.as_str())
        } else {
            self.photo_primary(&id, restoring) || RESTORE.contains(&id.as_str())
        };
        if !primary_ok
            || (video
                && data["video_model_id"]
                    .as_str()
                    .is_some_and(|id| !matches!(id, "" | "frame_by_frame" | LIVE_VIDEO)))
            || data["interpolation_model_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
            || data["audio_denoise"] == true
            || data["interpolation_bundle_dir"]
                .as_str()
                .is_some_and(|p| !p.is_empty())
        {
            return self.require_advanced();
        }
        for stage in data["stages"].as_array().into_iter().flatten() {
            if let Some(model) = stage["model_id"].as_str().filter(|id| !id.is_empty()) {
                self.require_model(model)?;
            }
            if let Some(fix) = stage["fix"].as_str() {
                if !FIXES.contains(&fix) {
                    return self.require_advanced();
                }
            }
            if let Some(step) = stage["step"].as_str() {
                if !matches!(step, "upscale" | "restore" | "video")
                    && !(if video { VIDEO_STEPS } else { PHOTO_STEPS }).contains(&step)
                {
                    return self.require_advanced();
                }
            } else if let Some(kind) = stage["kind"].as_str() {
                if matches!(
                    kind,
                    "remove"
                        | "remove_objects"
                        | "text"
                        | "remove_background"
                        | "colour"
                        | "colorize"
                        | "raw_denoise"
                        | "sdr_to_hdr"
                        | "deinterlace"
                        | "interpolate"
                        | "audio_denoise"
                ) {
                    return self.require_advanced();
                }
                if let Some(definition) =
                    crate::steps::registry().step_for_stage(kind, stage["fix"].as_str())
                {
                    let step = definition.id.as_str();
                    if !matches!(step, "upscale" | "restore" | "video")
                        && !FIXES.contains(&step)
                        && !(if video { VIDEO_STEPS } else { PHOTO_STEPS }).contains(&step)
                    {
                        return self.require_advanced();
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_retry_paths(
        self,
        state: &AppState,
        paths: &[std::path::PathBuf],
    ) -> AppResult<()> {
        if !self.compact {
            return Ok(());
        }
        let catalog = self.catalog(state)?;
        let root = state.model_root();
        let mut allowed = Vec::new();
        for model in catalog.models.iter().chain(&catalog.step_downloads) {
            allowed.push(root.join(&model.filename));
            if let Some(path) = &model.installed_path {
                allowed.push(path.into());
            }
        }
        for bundle in crate::catalog::bundles(&catalog) {
            allowed.push(root.join(&bundle.family));
            if let Some(path) = &bundle.installed_path {
                allowed.push(path.into());
            }
        }
        for model in crate::editing::bundled_entries()?
            .iter()
            .filter(|model| model.model_id == REFLECTION)
        {
            allowed.push(root.join(&model.family));
        }
        let resolved: std::collections::HashSet<_> = allowed
            .iter()
            .filter_map(|path| crate::grants::resolve_path(path).ok())
            .collect();
        for path in paths {
            if !crate::grants::resolve_path(path).is_ok_and(|path| resolved.contains(&path)) {
                return self.require_advanced();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_curated_catalog_keeps_exact_real_models_and_presets() {
        let full = crate::catalog::bundled_catalog().unwrap();
        let policy = ModelPolicy { compact: true };
        let compact = policy.filter_catalog(full.clone());
        let mut expected = PRIMARY.iter().chain(RESTORE).copied().collect::<Vec<_>>();
        expected.sort_unstable();
        let mut found = compact
            .models
            .iter()
            .map(|m| m.model_id.as_str())
            .collect::<Vec<_>>();
        found.sort_unstable();
        assert_eq!(found, expected);
        assert_eq!(
            compact
                .photo_models
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec![RECOVER]
        );
        assert_eq!(
            compact
                .video_models
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec![LIVE_VIDEO]
        );
        assert_eq!(
            compact
                .step_downloads
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec!["face_landmarker_bundle"]
        );
        assert!(compact.audio_models.is_empty() && compact.interpolation_models.is_empty());
        assert_eq!(
            compact
                .models
                .iter()
                .filter(|m| m.native_scale > 1 && m.preset_eligible)
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec![PULSE_FAST, DEFAULT_PHOTO_MODEL]
        );
        assert!(full.models.len() > compact.models.len());
        let advanced = ModelPolicy { compact: false }.filter_catalog(full.clone());
        assert_eq!(
            serde_json::to_value(advanced).unwrap(),
            serde_json::to_value(full).unwrap()
        );
        let mut edits = crate::editing::bundled_entries().unwrap().to_vec();
        policy.filter_edit_entries(&mut edits);
        assert_eq!(
            edits
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec![REFLECTION]
        );
    }

    #[test]
    fn studio_curated_migration_is_manual_and_keeps_saved_hidden_choices() {
        let policy = ModelPolicy { compact: true };
        let mut settings = UiSettings {
            task: "upscale".into(),
            selected_model_id: "hat_s_x4".into(),
            selected_video_model_id: "seedvr2_3b_q4".into(),
            suggestions: true,
            auto_recipe_on_open: true,
            video_interpolation: "x2".into(),
            video_clean_audio: true,
            fix_stages: vec![FixStageSelection {
                fix: "colour".into(),
                model_id: "ddcolor_modelscope".into(),
                ..Default::default()
            }],
            step_stages: vec![StepStageSelection {
                step: "remove".into(),
                ..Default::default()
            }],
            preset_pins: std::collections::BTreeMap::from([(
                "upscale/photo/best".into(),
                "hat_l_x4_imagenet".into(),
            )]),
            ..Default::default()
        };
        policy.normalize_settings(&mut settings);
        assert_eq!(settings.selected_model_id, DEFAULT_PHOTO_MODEL);
        assert_eq!(settings.selected_video_model_id, "frame_by_frame");
        assert!(settings.fix_stages.is_empty() && settings.step_stages.is_empty());
        assert!(
            !settings.suggestions && !settings.auto_recipe_on_open && !settings.video_clean_audio
        );
        assert_eq!(settings.video_interpolation, "off");
        assert_eq!(settings.preset_pins.len(), 1);
        let mut window = settings.clone();
        policy.filter_settings_view(&mut window);
        assert!(window.preset_pins.is_empty());
        policy.preserve_hidden_pins(&settings, &mut window);
        assert_eq!(window.preset_pins, settings.preset_pins);
        for id in [
            "winky_v2_fast_x4",
            "winky_v2_detailed_x4",
            "hat_l_x4_imagenet",
            RECOVER,
        ] {
            settings.selected_model_id = id.into();
            settings.photo_recover = true;
            policy.normalize_settings(&mut settings);
            assert_eq!(settings.selected_model_id, id);
            assert_eq!(settings.quality, "custom");
        }
        settings.task = "video".into();
        settings.fixes = vec!["faces".into(), "noise".into()];
        settings.step_stages = vec![
            StepStageSelection {
                step: "faces".into(),
                model_id: Some("localsr_faces_x1".into()),
                ..Default::default()
            },
            StepStageSelection {
                step: "grain".into(),
                ..Default::default()
            },
            StepStageSelection {
                step: "sharpen".into(),
                ..Default::default()
            },
        ];
        policy.normalize_settings(&mut settings);
        assert_eq!(settings.fixes, vec!["noise"]);
        assert_eq!(
            settings
                .step_stages
                .iter()
                .map(|s| s.step.as_str())
                .collect::<Vec<_>>(),
            vec!["sharpen"]
        );
        assert_eq!(settings.selected_model_id, PULSE_FAST);
        assert_eq!(settings.quality, "quick");
        let before = serde_json::to_value(&settings).unwrap();
        ModelPolicy { compact: false }.normalize_settings(&mut settings);
        assert_eq!(before, serde_json::to_value(settings).unwrap());
    }

    #[test]
    fn studio_curated_retries_require_explicit_advanced_for_old_hidden_models_and_steps() {
        let compact = ModelPolicy { compact: true };
        let allowed = serde_json::json!({"type":"job_request","data":{"model_path":"/models/pulse.safetensors","stages":[{"kind":"upscale","model_id":"localsr_quick_x4_v1","model_path":"/models/pulse.safetensors"},{"step":"grain"}]}});
        assert!(compact.validate_retry(&allowed).is_ok());
        let mut hidden = allowed.clone();
        hidden["data"]["stages"][0]["model_id"] = serde_json::json!("hat_s_x4");
        assert!(compact.validate_retry(&hidden).is_err());
        assert!(ModelPolicy { compact: false }
            .validate_retry(&hidden)
            .is_ok());
        let mut hidden_step = allowed;
        hidden_step["data"]["stages"][1]["step"] = serde_json::json!("remove");
        assert!(compact.validate_retry(&hidden_step).is_err());
    }
}
