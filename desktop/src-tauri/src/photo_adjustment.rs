use crate::error::{AppError, AppResult};
use image::{ImageDecoder, ImageEncoder, ImageReader};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Adjustments {
    exposure: i32,
    brightness: i32,
    highlights: i32,
    shadows: i32,
    contrast: i32,
    warmth: i32,
    saturation: i32,
}

impl Adjustments {
    fn curve(&self, v: f64) -> (f64, f64) {
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        let e = linear * (self.exposure as f64 / 100.).exp2();
        let t = if e <= 0.0031308 {
            12.92 * e
        } else {
            1.055 * e.powf(1. / 2.4) - 0.055
        }
        .min(1.);
        let weight = 4. * t * (1. - t);
        let light = t + weight
            * (0.2 * self.brightness as f64
                + 0.35 * (self.shadows as f64 * (1. - t) + self.highlights as f64 * t))
            / 100.;
        let tone = (light - 0.5) * (1. + self.contrast as f64 / 100.) + 0.5;
        (tone, weight * 0.14 * self.warmth as f64 / 100.)
    }

    fn validate(&self) -> AppResult<()> {
        if !(-200..=200).contains(&self.exposure)
            || [
                self.brightness,
                self.highlights,
                self.shadows,
                self.contrast,
                self.warmth,
                self.saturation,
            ]
            .iter()
            .any(|v| !(-100..=100).contains(v))
        {
            return Err(AppError::Validation("Invalid adjustment".into()));
        }
        Ok(())
    }

    fn table(&self, max: u16) -> Vec<(f64, f64)> {
        (0..=max)
            .map(|v| self.curve(v as f64 / f64::from(max)))
            .collect()
    }

    #[inline]
    fn corrected(&self, lut: &[(f64, f64)], rgb: [usize; 3]) -> [f64; 3] {
        let (r, warm) = lut[rgb[0]];
        let r = r + warm;
        let g = lut[rgb[1]].0;
        let (b, cool) = lut[rgb[2]];
        let b = b - cool;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let saturation = 1. + self.saturation as f64 / 100.;
        [r, g, b].map(|v| (luma + (v - luma) * saturation).clamp(0., 1.))
    }

    // Most engine outputs are 8 bit RGB/RGBA. Edit them in place: the former
    // pipeline always expanded to RGBA16 and allocated another full image to
    // encode. On an 8 GB M1 this competed with the model's unified memory.
    fn apply_u8(&self, pixels: &mut [u8], channels: usize) {
        let lut = self.table(255);
        for p in pixels.chunks_exact_mut(channels) {
            let rgb = self.corrected(&lut, [p[0] as usize, p[1] as usize, p[2] as usize]);
            for (dst, v) in p[..3].iter_mut().zip(rgb) {
                // Keep the former 16-bit-to-8-bit rounding at the boundary.
                let wide = (v * 65535.).round() as u16;
                *dst = ((u32::from(wide) + 128) / 257) as u8;
            }
        }
    }

    fn apply_u16(&self, pixels: &mut [u16], channels: usize) {
        let lut = self.table(u16::MAX);
        for p in pixels.chunks_exact_mut(channels) {
            let rgb = self.corrected(&lut, [p[0] as usize, p[1] as usize, p[2] as usize]);
            for (dst, v) in p[..3].iter_mut().zip(rgb) {
                *dst = (v * 65535.).round() as u16;
            }
        }
    }
}

pub(crate) fn export(source: &Path, destination: &Path, adjustments: Adjustments) -> AppResult<()> {
    encode(source, destination, adjustments, None).map(|_| ())
}

/// Only the engine's own verified output may be replaced, before the host publishes
/// its completion. A changed file or a failed encode leaves that file intact.
pub(crate) fn finish(source: &Path, adjustments: Adjustments, expected: &str) -> AppResult<String> {
    crate::results::ensure_not_linked(source)?;
    if expected.is_empty() || crate::catalog::sha256_file(source)? != expected {
        return Err(AppError::Validation(
            "Photo changed before adjustment".into(),
        ));
    }
    encode(source, source, adjustments, Some(expected))
}

fn encode(
    source: &Path,
    destination: &Path,
    adjustments: Adjustments,
    expected: Option<&str>,
) -> AppResult<String> {
    adjustments.validate()?;
    if !destination
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err(AppError::Validation("Photo adjustments require PNG".into()));
    }
    let folder = destination
        .parent()
        .ok_or_else(|| AppError::Validation("Choose a folder".into()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    encode_adjusted_png(
        std::fs::File::open(source)?,
        temporary.as_file_mut(),
        adjustments,
        expected.is_some(),
    )?;
    if let Some(expected) = expected {
        let digest = crate::catalog::sha256_file(temporary.path())?;
        crate::results::ensure_not_linked(source)?;
        if crate::catalog::sha256_file(source)? != expected {
            return Err(AppError::Validation(
                "Photo changed during adjustment".into(),
            ));
        }
        temporary.persist(destination).map_err(|e| e.error)?;
        Ok(digest)
    } else {
        temporary
            .persist_noclobber(destination)
            .map_err(|e| e.error)?;
        Ok(String::new())
    }
}

/// Encode through already-open files for Studio manual Save; neither the source file
/// nor the output directory can be redirected by replacing its path during export.
pub(crate) fn encode_adjusted_png(
    source: std::fs::File,
    destination: &mut std::fs::File,
    adjustments: Adjustments,
    preserve_narrow: bool,
) -> AppResult<()> {
    adjustments.validate()?;
    let bad_image = |e: image::ImageError| AppError::Validation(e.to_string());
    let mut decoder = ImageReader::new(std::io::BufReader::new(source))
        .with_guessed_format()?
        .into_decoder()
        .map_err(bad_image)?;
    let depth = decoder.color_type().bytes_per_pixel() / decoder.color_type().channel_count();
    let alpha = decoder.color_type().has_alpha();
    let orientation = decoder.orientation().map_err(bad_image)?;
    let profile = decoder.icc_profile().map_err(bad_image)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 100_000_000 {
        return Err(AppError::Validation(
            "The photo is too large for this editor.".into(),
        ));
    }
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(bad_image)?;
    image.apply_orientation(orientation);
    // In-place and preserve the original engine output depth and alpha. Save
    // adjusted copies as 16 bit as before. DynamicImage::as_bytes borrows the
    // native-endian pixels; no second full-resolution allocation is required.
    let narrow = preserve_narrow && depth == 1;
    let pixels = match (narrow, alpha) {
        (true, true) => {
            let mut p = image.into_rgba8();
            adjustments.apply_u8(p.as_mut(), 4);
            image::DynamicImage::ImageRgba8(p)
        }
        (true, false) => {
            let mut p = image.into_rgb8();
            adjustments.apply_u8(p.as_mut(), 3);
            image::DynamicImage::ImageRgb8(p)
        }
        (false, true) => {
            let mut p = image.into_rgba16();
            adjustments.apply_u16(p.as_mut(), 4);
            image::DynamicImage::ImageRgba16(p)
        }
        (false, false) => {
            let mut p = image.into_rgb16();
            adjustments.apply_u16(p.as_mut(), 3);
            image::DynamicImage::ImageRgb16(p)
        }
    };
    let mut encoder = image::codecs::png::PngEncoder::new(destination);
    if let Some(profile) = profile {
        encoder
            .set_icc_profile(profile)
            .map_err(|e| AppError::Validation(e.to_string()))?;
    }
    encoder
        .write_image(
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            pixels.color().into(),
        )
        .map_err(bad_image)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_size_alpha_and_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input.png");
        let target = dir.path().canonicalize().unwrap().join("output.png");
        let input = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
            2100,
            3,
            image::Rgba([15000, 15000, 15000, 12345]),
        );
        input.save(&source).unwrap();
        let a = || Adjustments {
            exposure: 100,
            brightness: 0,
            contrast: 0,
            shadows: 0,
            highlights: 0,
            warmth: 0,
            saturation: 0,
        };
        export(&source, &target, a()).unwrap();
        let output = image::open(&target).unwrap().into_rgba16();
        assert_eq!(output.dimensions(), input.dimensions());
        assert_eq!(output.get_pixel(0, 0)[3], 12345);
        assert!(output.get_pixel(0, 0)[0] > 15000);
        assert!(export(&source, &target, a()).is_err());
        let hash = crate::catalog::sha256_file(&target).unwrap();
        assert!(finish(&target, a(), "wrong").is_err());
        let changed = finish(&target, a(), &hash).unwrap();
        assert_ne!(hash, changed);
        assert_eq!(changed, crate::catalog::sha256_file(&target).unwrap());
    }

    #[test]
    fn real_photo_all_sliders_and_idempotent_engine_completion() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/photo_check/fol_oak_clean.jpg");
        let photo = image::open(&source)
            .expect("project photo fixture")
            .into_rgb8();
        let size = photo.dimensions();
        let neutral = || Adjustments {
            exposure: 0,
            brightness: 0,
            highlights: 0,
            shadows: 0,
            contrast: 0,
            warmth: 0,
            saturation: 0,
        };
        let variations = [
            Adjustments {
                exposure: 70,
                ..neutral()
            },
            Adjustments {
                brightness: 50,
                ..neutral()
            },
            Adjustments {
                highlights: -40,
                ..neutral()
            },
            Adjustments {
                shadows: 50,
                ..neutral()
            },
            Adjustments {
                contrast: 30,
                ..neutral()
            },
            Adjustments {
                warmth: 30,
                ..neutral()
            },
            Adjustments {
                saturation: -50,
                ..neutral()
            },
        ];
        for (i, a) in variations.into_iter().enumerate() {
            let path = base.join(format!("actual-{i}.png"));
            photo.save(&path).unwrap();
            let original = crate::catalog::sha256_file(&path).unwrap();
            let changed = finish(&path, a.clone(), &original).unwrap();
            assert_ne!(original, changed, "slider {i}");
            let actual = image::open(&path).unwrap();
            assert_eq!(actual.color(), image::ColorType::Rgb8);
            assert_eq!((actual.width(), actual.height()), size);
            assert_ne!(actual.into_rgb8().as_raw(), photo.as_raw());
            // A duplicate engine completion has the original digest and cannot
            // apply the curve again or overwrite the already adjusted output.
            assert!(finish(&path, a, &original).is_err());
            assert_eq!(crate::catalog::sha256_file(&path).unwrap(), changed);
        }
    }

    #[test]
    fn fast_rgb8_curve_matches_original_wide_curve_and_keeps_alpha() {
        let a = Adjustments {
            exposure: 70,
            brightness: -15,
            shadows: 32,
            highlights: -20,
            warmth: 35,
            saturation: -22,
            contrast: 10,
        };
        let mut narrow = vec![2, 60, 127, 123, 240, 182, 0, 7];
        let mut wide: Vec<u16> = narrow.iter().map(|x| u16::from(*x) * 257).collect();
        a.apply_u8(&mut narrow, 4);
        a.apply_u16(&mut wide, 4);
        let reference: Vec<u8> = wide
            .iter()
            .map(|x| ((u32::from(*x) + 128) / 257) as u8)
            .collect();
        assert_eq!(reference, narrow);
        assert_eq!((narrow[3], narrow[7]), (123, 7));
    }
    #[test]
    #[ignore = "opt-in performance comparison on the current Mac"]
    fn benchmark_studio_4k_rgb8_correction() {
        let photo = image::open(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/photo_check/fol_oak_clean.jpg"),
        )
        .unwrap()
        .into_rgb8();
        let photo =
            image::imageops::resize(&photo, 3840, 2160, image::imageops::FilterType::Triangle);
        let a = Adjustments {
            exposure: 40,
            brightness: 15,
            highlights: -20,
            shadows: 20,
            contrast: 15,
            warmth: 20,
            saturation: 10,
        };
        let start = std::time::Instant::now();
        let mut old = image::DynamicImage::ImageRgb8(photo.clone()).into_rgba16();
        a.apply_u16(old.as_mut(), 4);
        let old_encoded: Vec<u8> = old
            .pixels()
            .flat_map(|p| p.0[..3].iter().map(|v| ((u32::from(*v) + 128) / 257) as u8))
            .collect();
        let old_time = start.elapsed();
        let mut narrow = photo.into_raw();
        let start = std::time::Instant::now();
        a.apply_u8(&mut narrow, 3);
        let new_time = start.elapsed();
        assert_eq!(narrow, old_encoded);
        println!("4K RGB8 correction (pixels identical): previous {:?}, in-place {:?}; prior pixel+encode buffers {} bytes, in-place {} bytes", old_time, new_time, 3840*2160*11, narrow.len());
    }
}
