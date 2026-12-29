/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Draw the icons, so that no image file is necessary and any size is sharp.
//!
//! They differ by their shape, not only by their color.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// A grey ring.
    Stopped,
    /// A blue ring around a dot.
    Waiting,
    /// A green disc with a check mark.
    Connected,
    /// An orange triangle with an exclamation mark.
    Problem,
}

type Color = [f32; 3];

const GREY: Color = [0.55, 0.55, 0.55];
const BLUE: Color = [0.16, 0.55, 0.95];
const GREEN: Color = [0.13, 0.65, 0.29];
const ORANGE: Color = [0.98, 0.65, 0.05];
const WHITE: Color = [1.0, 1.0, 1.0];
const BLACK: Color = [0.1, 0.1, 0.1];

/// Each pixel is the average of `SAMPLES * SAMPLES` points.
const SAMPLES: usize = 4;

impl Icon {
    /// Return the pixels (blue, green, red, alpha), from the top left corner. The colors are not
    /// multiplied by alpha.
    pub fn draw(self, size: usize) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(size * size * 4);
        let scale = (size * SAMPLES) as f32;
        for y in 0..size {
            for x in 0..size {
                let mut sum = [0.0f32; 3];
                let mut count = 0.0f32;
                for i in 0..SAMPLES * SAMPLES {
                    let sample_x = (x * SAMPLES + i % SAMPLES) as f32 + 0.5;
                    let sample_y = (y * SAMPLES + i / SAMPLES) as f32 + 0.5;
                    if let Some(color) = self.color_at(sample_x / scale, sample_y / scale) {
                        for (total, component) in sum.iter_mut().zip(color) {
                            *total += component;
                        }
                        count += 1.0;
                    }
                }
                let component = |i: usize| (sum[i] / count.max(1.0) * 255.0).round() as u8;
                let alpha = (count / (SAMPLES * SAMPLES) as f32 * 255.0).round() as u8;
                pixels.extend([component(2), component(1), component(0), alpha]);
            }
        }
        pixels
    }

    /// Return the color of a point of the unit square, or `None` if it is transparent.
    fn color_at(self, x: f32, y: f32) -> Option<Color> {
        let radius = (x - 0.5).hypot(y - 0.5);
        match self {
            Icon::Stopped => (0.28..0.45).contains(&radius).then_some(GREY),
            Icon::Waiting => (radius < 0.16 || (0.31..0.46).contains(&radius)).then_some(BLUE),
            Icon::Connected => {
                let check = distance_to_segment((x, y), (0.27, 0.52), (0.43, 0.68)) < 0.07
                    || distance_to_segment((x, y), (0.43, 0.68), (0.73, 0.35)) < 0.07;
                match (check, radius < 0.48) {
                    (true, _) => Some(WHITE),
                    (false, true) => Some(GREEN),
                    (false, false) => None,
                }
            }
            Icon::Problem => {
                let bar = distance_to_segment((x, y), (0.5, 0.4), (0.5, 0.6)) < 0.065;
                let dot = (x - 0.5).hypot(y - 0.79) < 0.075;
                // half of the width of the triangle at this height
                let half_width = (y - 0.04) * 0.52;
                let inside = (0.04..0.95).contains(&y) && (x - 0.5).abs() < half_width;
                match (bar || dot, inside) {
                    (true, _) => Some(BLACK),
                    (false, true) => Some(ORANGE),
                    (false, false) => None,
                }
            }
        }
    }
}

fn distance_to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let projection = ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / (dx * dx + dy * dy);
    let t = projection.clamp(0.0, 1.0);
    (point.0 - from.0 - t * dx).hypot(point.1 - from.1 - t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_different() {
        let icons = [Icon::Stopped, Icon::Waiting, Icon::Connected, Icon::Problem];
        for size in [16, 20, 32] {
            let images: Vec<_> = icons.iter().map(|icon| icon.draw(size)).collect();
            for (i, image) in images.iter().enumerate() {
                assert_eq!(size * size * 4, image.len());
                // the corners are transparent, but not everything
                assert_eq!(0, image[3]);
                assert!(image.chunks(4).any(|pixel| pixel[3] == 255));
                // the shapes (not only the colors) are different
                let shape = |image: &[u8]| -> Vec<bool> {
                    image.chunks(4).map(|pixel| pixel[3] > 127).collect()
                };
                for other in &images[i + 1..] {
                    assert_ne!(shape(image), shape(other));
                }
            }
        }
    }
}
