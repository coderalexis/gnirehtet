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

//! Draw the few shapes of the window with smooth edges, at any size.

/// Red, green, blue.
pub type Rgb = [u8; 3];

pub struct Canvas {
    width: usize,
    height: usize,
    // blue, green, red, unused
    pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Remove a margin on each side.
    pub fn shrink(self, margin: f32) -> Self {
        Self {
            x: self.x + margin,
            y: self.y + margin,
            width: self.width - 2.0 * margin,
            height: self.height - 2.0 * margin,
        }
    }
}

impl Canvas {
    pub fn new(width: usize, height: usize, background: Rgb) -> Self {
        let [red, green, blue] = background;
        Self {
            width,
            height,
            pixels: [blue, green, red, 0].repeat(width * height),
        }
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.width as f32,
            height: self.height as f32,
        }
    }

    /// Return the pixels (blue, green, red, unused), from the top left corner.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Fill a rectangle having rounded corners (this is a disc if the radius is half of its size).
    pub fn fill(&mut self, rect: Rect, radius: f32, color: Rgb) {
        let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0);
        let center = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        for y in 0..self.height {
            for x in 0..self.width {
                // the distance to the edge, negative inside
                let dx = (x as f32 + 0.5 - center.0).abs() - rect.width / 2.0 + radius;
                let dy = (y as f32 + 0.5 - center.1).abs() - rect.height / 2.0 + radius;
                let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                self.blend(x, y, color, (0.5 - distance).clamp(0.0, 1.0));
            }
        }
    }

    /// Draw an image of the same size, containing blue, green, red and alpha.
    pub fn draw(&mut self, image: &[u8]) {
        for (i, pixel) in image.as_chunks::<4>().0.iter().enumerate() {
            let color = [pixel[2], pixel[1], pixel[0]];
            let alpha = f32::from(pixel[3]) / 255.0;
            self.blend(i % self.width, i / self.width, color, alpha);
        }
    }

    fn blend(&mut self, x: usize, y: usize, color: Rgb, alpha: f32) {
        let start = (y * self.width + x) * 4;
        let [red, green, blue] = color;
        for (value, new) in self.pixels[start..].iter_mut().zip([blue, green, red]) {
            let old = f32::from(*value);
            *value = (old + (f32::from(new) - old) * alpha).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgb = [255; 3];
    const COLOR: Rgb = [10, 20, 30];

    fn pixel(canvas: &Canvas, x: usize, y: usize) -> Rgb {
        let start = (y * canvas.width + x) * 4;
        let pixel = &canvas.pixels()[start..start + 3];
        [pixel[2], pixel[1], pixel[0]]
    }

    #[test]
    fn rounded_rectangle() {
        let mut canvas = Canvas::new(40, 20, WHITE);
        canvas.fill(canvas.rect(), 10.0, COLOR);
        for (x, y) in [(0, 0), (39, 0), (0, 19), (39, 19)] {
            assert_eq!(WHITE, pixel(&canvas, x, y));
        }
        for (x, y) in [(20, 0), (20, 19), (1, 10), (38, 10)] {
            assert_eq!(COLOR, pixel(&canvas, x, y));
        }
        // the edge is smooth
        assert!((0..20).any(|x| ![WHITE, COLOR].contains(&pixel(&canvas, x, 2))));
    }

    #[test]
    fn square_and_margin() {
        let mut canvas = Canvas::new(10, 10, WHITE);
        canvas.fill(canvas.rect().shrink(2.0), 0.0, COLOR);
        assert_eq!(WHITE, pixel(&canvas, 1, 5));
        assert_eq!(COLOR, pixel(&canvas, 2, 2));
        assert_eq!(COLOR, pixel(&canvas, 7, 7));
        assert_eq!(WHITE, pixel(&canvas, 5, 8));
    }

    #[test]
    fn transparent_image() {
        let mut canvas = Canvas::new(2, 1, WHITE);
        canvas.draw(&[30, 20, 10, 255, 30, 20, 10, 0]);
        assert_eq!(COLOR, pixel(&canvas, 0, 0));
        assert_eq!(WHITE, pixel(&canvas, 1, 0));
    }
}
