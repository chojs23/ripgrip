//! The part of a map that is on the screen.

use super::{Extent, geometry::At};

/// Lines go on for a bit outside of the screen, so that their ends do not show.
const MARGIN: f64 = 16.;
/// Points of a line that are closer to each other look like one.
const NEAR: f32 = 0.75;
/// Between the shapes and the edge of the screen.
const PADDING: f32 = 40.;

/// In pixels, from the top left corner of the map on the screen.
pub type Pixel = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub center: At,
    /// How many pixels the whole map would take.
    pub scale: f64,
    /// Of the screen.
    pub size: Pixel,
}

impl View {
    /// Shows all of it, but nothing larger than this.
    pub fn around(extent: &Extent, size: Pixel, max_scale: f64) -> Self {
        let (min, max) = (extent.min, extent.max);
        let room = |length: f32| f64::from((length - 2. * PADDING).max(1.));
        let scale = (room(size.0) / (max.x - min.x)).min(room(size.1) / (max.y - min.y));
        let center = At { x: (min.x + max.x) / 2., y: (min.y + max.y) / 2. };
        Self { center, scale: scale.min(max_scale), size }
    }

    pub fn pixel(&self, at: &At) -> Pixel {
        let along = |at: f64, center: f64, size: f32| ((at - center) * self.scale) as f32 + size / 2.;
        (along(at.x, self.center.x, self.size.0), along(at.y, self.center.y, self.size.1))
    }

    pub fn at(&self, pixel: Pixel) -> At {
        let along = |pixel: f32, center: f64, size: f32| center + f64::from(pixel - size / 2.) / self.scale;
        At { x: along(pixel.0, self.center.x, self.size.0), y: along(pixel.1, self.center.y, self.size.1) }
    }

    /// What is under the pixel stays there.
    pub fn zoomed(&self, factor: f64, around: Pixel, scales: (f64, f64)) -> Self {
        let at = self.at(around);
        let scale = (self.scale * factor).clamp(scales.0, scales.1);
        let along = |at: f64, center: f64| at + (center - at) * self.scale / scale;
        Self { center: At { x: along(at.x, self.center.x), y: along(at.y, self.center.y) }, scale, ..*self }
    }

    /// Follows the pointer that has moved by this. The map itself stays in reach.
    pub fn moved(&self, by: Pixel) -> Self {
        let along = |center: f64, by: f32| (center - f64::from(by) / self.scale).clamp(0., 1.);
        Self { center: At { x: along(self.center.x, by.0), y: along(self.center.y, by.1) }, ..*self }
    }

    /// The part of the map that is on the screen, and a bit around it.
    pub fn extent(&self) -> Extent {
        let half = |size: f32| (f64::from(size) / 2. + MARGIN) / self.scale;
        let (x, y) = (half(self.size.0), half(self.size.1));
        let At { x: center_x, y: center_y } = self.center;
        Extent { min: At { x: center_x - x, y: center_y - y }, max: At { x: center_x + x, y: center_y + y } }
    }

    /// The part of a ring that is on the screen. The ends along the edge of the screen are only
    /// there to fill it.
    pub fn ring(&self, ring: &[At], extent: &Extent) -> Vec<Pixel> {
        let screen = self.extent();
        if !screen.touches(extent) {
            return Vec::new();
        }
        if screen.contains(extent) {
            return self.thin(ring.iter());
        }
        // Sutherland-Hodgman: one edge of the screen after the other cuts something off.
        let mut ring = ring.to_vec();
        for edge in screen.edges() {
            let mut kept = Vec::with_capacity(ring.len());
            let Some(mut before) = ring.last().copied() else { break };
            for at in ring {
                if edge.is_inside(&at) != edge.is_inside(&before) {
                    kept.push(edge.crossing(&before, &at));
                }
                if edge.is_inside(&at) {
                    kept.push(at);
                }
                before = at;
            }
            ring = kept;
        }
        self.thin(ring.iter())
    }

    /// The parts of a line that are on the screen.
    pub fn line(&self, line: &[At], extent: &Extent) -> Vec<Vec<Pixel>> {
        let screen = self.extent();
        if !screen.touches(extent) {
            return Vec::new();
        }
        if screen.contains(extent) {
            return vec![self.thin(line.iter())];
        }
        let mut parts: Vec<Vec<At>> = Vec::new();
        let mut goes_on = false;
        for pair in line.windows(2) {
            let seen = screen.edges().iter().try_fold((pair[0], pair[1]), |(from, to), edge| {
                match (edge.is_inside(&from), edge.is_inside(&to)) {
                    (true, true) => Some((from, to)),
                    (true, false) => Some((from, edge.crossing(&from, &to))),
                    (false, true) => Some((edge.crossing(&from, &to), to)),
                    (false, false) => None,
                }
            });
            match (seen, parts.last_mut()) {
                (Some((_, to)), Some(part)) if goes_on => part.push(to),
                (Some((from, to)), _) => parts.push(vec![from, to]),
                (None, _) => {}
            }
            goes_on = seen.is_some_and(|(_, to)| to == pair[1]);
        }
        parts.iter().map(|part| self.thin(part.iter())).collect()
    }

    fn thin<'a>(&self, points: impl ExactSizeIterator<Item = &'a At>) -> Vec<Pixel> {
        let last = points.len().saturating_sub(1);
        let mut thin: Vec<Pixel> = Vec::new();
        for (index, at) in points.enumerate() {
            let (x, y) = self.pixel(at);
            let is_near = thin.last().is_some_and(|before| (before.0 - x).hypot(before.1 - y) < NEAR);
            if !is_near || index == last {
                thin.push((x, y));
            }
        }
        thin
    }
}
