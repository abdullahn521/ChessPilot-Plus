//! Pillow-compatible RGB Lanczos/letterbox contract; see third_party/Pillow-LICENSE.txt.
use std::{f64::consts::PI, sync::Arc};
const INPUT_SIZE: usize = 640;
const PRECISION: i64 = 1 << 22;

#[derive(Debug, Clone)]
pub struct RgbFrame {
    width: usize,
    height: usize,
    pixels: Arc<Vec<u8>>,
}
impl RgbFrame {
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Result<Self, String> {
        let count = width
            .checked_mul(height)
            .filter(|&n| n > 0 && n <= 64 * 1024 * 1024)
            .ok_or("Invalid frame dimensions")?;
        if count.checked_mul(3) != Some(pixels.len()) {
            return Err("RGB frame length does not match dimensions".into());
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
        })
    }
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn pixels(&self) -> &[u8] {
        self.pixels.as_slice()
    }
    pub fn mask(&mut self, rect: [usize; 4], value: u8) -> Result<(), String> {
        let [left, top, right, bottom] = rect;
        if left >= right || top >= bottom || right > self.width || bottom > self.height {
            return Err("Mask is outside the frame".into());
        }
        let pixels = Arc::make_mut(&mut self.pixels);
        for y in top..bottom {
            pixels[(y * self.width + left) * 3..(y * self.width + right) * 3].fill(value);
        }
        Ok(())
    }
    pub fn crop(&self, rect: [usize; 4]) -> Result<Self, String> {
        let [left, top, right, bottom] = rect;
        if left >= right || top >= bottom || right > self.width || bottom > self.height {
            return Err("Crop is outside the frame".into());
        }
        let mut pixels = Vec::with_capacity((right - left) * (bottom - top) * 3);
        for y in top..bottom {
            pixels.extend_from_slice(
                &self.pixels[(y * self.width + left) * 3..(y * self.width + right) * 3],
            );
        }
        Self::new(right - left, bottom - top, pixels)
    }
    pub fn resize(&self, width: usize, height: usize) -> Result<Self, String> {
        if width == 0
            || height == 0
            || width
                .checked_mul(height)
                .is_none_or(|n| n > 64 * 1024 * 1024)
        {
            return Err("Invalid resize dimensions".into());
        }
        let intermediate = width
            .checked_mul(self.height)
            .filter(|&n| n <= 64 * 1024 * 1024)
            .ok_or("Resize intermediate exceeds frame limit")?;
        let mut horizontal = vec![0; intermediate * 3];
        if width == self.width {
            horizontal.copy_from_slice(self.pixels());
        } else {
            let coefficients = coefficients(self.width, width);
            for (source, destination) in self
                .pixels
                .chunks_exact(self.width * 3)
                .zip(horizontal.chunks_exact_mut(width * 3))
            {
                for ((start, weights), pixel) in
                    coefficients.iter().zip(destination.chunks_exact_mut(3))
                {
                    let mut sum = [PRECISION / 2; 3];
                    for (&weight, sample) in
                        weights.iter().zip(source[*start * 3..].chunks_exact(3))
                    {
                        sum[0] += i64::from(sample[0]) * weight;
                        sum[1] += i64::from(sample[1]) * weight;
                        sum[2] += i64::from(sample[2]) * weight;
                    }
                    for (value, sum) in pixel.iter_mut().zip(sum) {
                        *value = (sum >> 22).clamp(0, 255) as u8;
                    }
                }
            }
        }
        if height == self.height {
            return Self::new(width, height, horizontal);
        }
        let mut pixels = vec![0; width * height * 3];
        let row_bytes = width * 3;
        let mut sums = vec![0; row_bytes];
        for ((start, weights), destination) in coefficients(self.height, height)
            .into_iter()
            .zip(pixels.chunks_exact_mut(row_bytes))
        {
            sums.fill(PRECISION / 2);
            // Apply each coefficient to the entire contiguous input row. This
            // keeps neighbouring RGB bytes together and the accumulator row hot.
            for (source, weight) in horizontal[start * row_bytes..]
                .chunks_exact(row_bytes)
                .zip(weights)
            {
                for (sum, &sample) in sums.iter_mut().zip(source) {
                    *sum += i64::from(sample) * weight;
                }
            }
            for (value, &sum) in destination.iter_mut().zip(&sums) {
                *value = (sum >> 22).clamp(0, 255) as u8;
            }
        }
        Self::new(width, height, pixels)
    }
}
fn coefficients(input: usize, output: usize) -> Vec<(usize, Vec<i64>)> {
    let scale = input as f64 / output as f64;
    let filter_scale = scale.max(1.0);
    let support = 3.0 * filter_scale;
    (0..output)
        .map(|x| {
            let center = (x as f64 + 0.5) * scale;
            let start = ((center - support + 0.5) as i64).max(0) as usize;
            let end = ((center + support + 0.5) as usize).min(input);
            let raw: Vec<_> = (start..end)
                .map(|i| {
                    let distance = (i as f64 - center + 0.5) / filter_scale;
                    if !(-3.0..3.0).contains(&distance) {
                        0.0
                    } else {
                        sinc(distance) * sinc(distance / 3.0)
                    }
                })
                .collect();
            let total: f64 = raw.iter().sum();
            let weights = raw
                .into_iter()
                .map(|w| {
                    if total == 0.0 {
                        0
                    } else {
                        (w / total * PRECISION as f64).round() as i64
                    }
                })
                .collect();
            (start, weights)
        })
        .collect()
}
fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (x * PI).sin() / (x * PI)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Letterbox {
    pub x_offset: usize,
    pub y_offset: usize,
    pub scale: f64,
}
pub fn preprocess_image(frame: &RgbFrame) -> Result<(Vec<f32>, Letterbox), String> {
    let scale =
        (INPUT_SIZE as f64 / frame.width as f64).min(INPUT_SIZE as f64 / frame.height as f64);
    let width = (frame.width as f64 * scale) as usize;
    let height = (frame.height as f64 * scale) as usize;
    let resized = frame.resize(width, height)?;
    let x_offset = (INPUT_SIZE - width) / 2;
    let y_offset = (INPUT_SIZE - height) / 2;
    let plane = INPUT_SIZE * INPUT_SIZE;
    let mut tensor = vec![0.0; 3 * plane];
    for y in 0..height {
        for x in 0..width {
            for channel in 0..3 {
                tensor[channel * plane + (y + y_offset) * INPUT_SIZE + x + x_offset] =
                    resized.pixels[(y * width + x) * 3 + channel] as f32 / 255.0;
            }
        }
    }
    Ok((
        tensor,
        Letterbox {
            x_offset,
            y_offset,
            scale,
        },
    ))
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn frame_handoff_shares_pixels_and_overlay_mask_does_not_modify_original() {
        let captured = RgbFrame::new(2, 2, vec![120; 12]).unwrap();
        let mut for_detection = captured.clone();
        assert_eq!(captured.pixels().as_ptr(), for_detection.pixels().as_ptr());
        for_detection.mask([0, 0, 1, 1], 0).unwrap();
        assert_eq!(&for_detection.pixels()[..6], &[0, 0, 0, 120, 120, 120]);
        assert_eq!(captured.pixels(), &[120; 12]);
    }

    #[test]
    fn cache_local_rgb_vertical_pass_is_byte_identical_to_reference() {
        for (width, from, to) in [(23, 211, 31), (39, 37, 129), (640, 1, 9), (87, 3, 1)] {
            let data: Vec<u8> = (0..width * from * 3)
                .map(|index| ((index * 193) ^ (index / 13)) as u8)
                .collect();
            let original = RgbFrame::new(width, from, data).unwrap();
            let actual = original.resize(width, to).unwrap();
            for (y, (start, weights)) in coefficients(from, to).iter().enumerate() {
                for x in 0..width {
                    for channel in 0..3 {
                        let sum =
                            weights
                                .iter()
                                .enumerate()
                                .fold(PRECISION / 2, |sum, (i, weight)| {
                                    let byte =
                                        original.pixels()[((start + i) * width + x) * 3 + channel];
                                    sum + i64::from(byte) * weight
                                });
                        assert_eq!(
                            actual.pixels()[(y * width + x) * 3 + channel],
                            (sum >> 22).clamp(0, 255) as u8
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cache_local_rgb_horizontal_pass_is_byte_identical_to_reference() {
        for (source_width, destination_width) in [(192usize, 84usize), (37, 117), (1, 19)] {
            let height = 9;
            let data: Vec<u8> = (0..source_width * height * 3)
                .map(|index| ((index * 193) ^ (index / 13)) as u8)
                .collect();
            let original = RgbFrame::new(source_width, height, data).unwrap();
            let resized = original.resize(destination_width, height).unwrap();
            for (x, (start, weights)) in coefficients(source_width, destination_width)
                .iter()
                .enumerate()
            {
                for y in 0..height {
                    for channel in 0..3 {
                        let sum =
                            weights
                                .iter()
                                .enumerate()
                                .fold(PRECISION / 2, |sum, (i, weight)| {
                                    sum + i64::from(
                                        original.pixels()
                                            [(y * source_width + start + i) * 3 + channel],
                                    ) * weight
                                });
                        assert_eq!(
                            resized.pixels()[(y * destination_width + x) * 3 + channel],
                            (sum >> 22).clamp(0, 255) as u8
                        );
                    }
                }
            }
        }
    }
}
