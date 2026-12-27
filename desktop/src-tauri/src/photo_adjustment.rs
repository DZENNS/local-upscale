use crate::error::{AppError, AppResult};
use image::{ImageDecoder, ImageReader, ImageEncoder, ExtendedColorType};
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
        let linear = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let e = linear * (self.exposure as f64 / 100.).exp2();
        let t = if e <= 0.0031308 { 12.92 * e } else { 1.055 * e.powf(1. / 2.4) - 0.055 }.min(1.);
        let weight = 4. * t * (1. - t);
        let light = t + weight * (0.2 * self.brightness as f64 + 0.35 *
            (self.shadows as f64 * (1. - t) + self.highlights as f64 * t)) / 100.;
        let tone = (light - 0.5) * (1. + self.contrast as f64 / 100.) + 0.5;
        (tone, weight * 0.14 * self.warmth as f64 / 100.)
    }

    fn apply(&self, image: &mut image::ImageBuffer<image::Rgba<u16>, Vec<u16>>) -> AppResult<()> {
        if !(-200..=200).contains(&self.exposure) ||
            [self.brightness, self.highlights, self.shadows, self.contrast, self.warmth, self.saturation]
                .iter().any(|v| !(-100..=100).contains(v)) {
            return Err(AppError::Validation("Invalid adjustment".into()));
        }
        let lut: Vec<_> = (0..=u16::MAX).map(|v| self.curve(v as f64 / 65535.)).collect();
        let saturation = 1. + self.saturation as f64 / 100.;
        for pixel in image.pixels_mut() {
            let (r, warm) = lut[pixel[0] as usize];
            let r = r + warm;
            let g = lut[pixel[1] as usize].0;
            let (b, cool) = lut[pixel[2] as usize];
            let b = b - cool;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            for (index, v) in [r, g, b].into_iter().enumerate() {
                pixel[index] = ((luma + (v - luma) * saturation).clamp(0., 1.) * 65535.).round() as u16;
            }
        }
        Ok(())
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
        return Err(AppError::Validation("Photo changed before adjustment".into()));
    }
    encode(source, source, adjustments, Some(expected))
}

fn encode(source: &Path, destination: &Path, adjustments: Adjustments, expected: Option<&str>) -> AppResult<String> {
    let bad_image = |e: image::ImageError| AppError::Validation(e.to_string());
    let mut decoder = ImageReader::open(source)?.with_guessed_format()?.into_decoder().map_err(bad_image)?;
    let depth = decoder.color_type().bytes_per_pixel() / decoder.color_type().channel_count();
    let alpha = decoder.color_type().has_alpha();
    let orientation = decoder.orientation().map_err(bad_image)?;
    let profile = decoder.icc_profile().map_err(bad_image)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 100_000_000 {
        return Err(AppError::Validation("The photo is too large for this editor.".into()));
    }
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(bad_image)?;
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba16();
    adjustments.apply(&mut pixels)?;
    let folder = destination.parent().ok_or_else(|| AppError::Validation("Choose a folder".into()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    if expected.is_some() && !destination.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
        return Err(AppError::Validation("Photo adjustments require PNG".into()));
    }
    let mut encoder = image::codecs::png::PngEncoder::new(temporary.as_file_mut());
    if let Some(profile) = profile {
        encoder.set_icc_profile(profile).map_err(|e| AppError::Validation(e.to_string()))?;
    }
    let narrow = expected.is_some() && depth == 1;
    let channels = if alpha { 4 } else { 3 };
    let bytes: Vec<u8> = if narrow {
        pixels.pixels().flat_map(|p| p.0[..channels].iter().map(|v| ((u32::from(*v) + 128) / 257) as u8)).collect()
    } else {
        pixels.pixels().flat_map(|p| p.0[..channels].iter().flat_map(|v| v.to_ne_bytes())).collect()
    };
    let color = match (narrow, alpha) {
        (true,true) => ExtendedColorType::Rgba8,
        (true,false) => ExtendedColorType::Rgb8,
        (false,true) => ExtendedColorType::Rgba16,
        (false,false) => ExtendedColorType::Rgb16,
    };
    encoder.write_image(&bytes, pixels.width(), pixels.height(), color).map_err(bad_image)?;
    if let Some(expected) = expected {
        let digest = crate::catalog::sha256_file(temporary.path())?;
        if crate::catalog::sha256_file(source)? != expected {
            return Err(AppError::Validation("Photo changed during adjustment".into()));
        }
        temporary.persist(destination).map_err(|e| e.error)?;
        Ok(digest)
    } else {
        temporary.persist_noclobber(destination).map_err(|e| e.error)?;
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_size_alpha_and_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input.png");
        let target = dir.path().canonicalize().unwrap().join("output.png");
        let input = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(2100, 3, image::Rgba([15000, 15000, 15000, 12345]));
        input.save(&source).unwrap();
        let a = || Adjustments { exposure: 100, brightness: 0, contrast: 0, shadows: 0, highlights: 0, warmth: 0, saturation: 0 };
        export(&source, &target, a()).unwrap();
        let output = image::open(&target).unwrap().into_rgba16();
        assert_eq!(output.dimensions(), input.dimensions());
        assert_eq!(output.get_pixel(0,0)[3], 12345);
        assert!(output.get_pixel(0,0)[0] > 15000);
        assert!(export(&source, &target, a()).is_err());
        let hash = crate::catalog::sha256_file(&target).unwrap();
        assert!(finish(&target, a(), "wrong").is_err());
        let changed = finish(&target, a(), &hash).unwrap();
        assert_ne!(hash, changed);
        assert_eq!(changed, crate::catalog::sha256_file(&target).unwrap());
    }
}
