//! Rectangle geometry parsing, monitor layout math and validation.

use std::fmt;

/// A rectangle in Hyprland/Wayland logical coordinates.
///
/// Coordinates may be negative when monitors are arranged to the left of or
/// above the primary monitor. Width and height are always positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Geometry {
    /// Construct a validated geometry. Width and height must be non-zero and
    /// fit into the signed 32-bit fields expected by wf-recorder.
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err(format!(
                "geometry {x},{y} {width}x{height} has a zero width or height"
            ));
        }
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(format!(
                "geometry {x},{y} {width}x{height} is larger than wf-recorder supports"
            ));
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Parse slurp's geometry format, for example `-10,20 640x360`.
    ///
    /// The parser is strict about structure but tolerant of repeated spaces
    /// around the position and size tokens.
    pub fn parse_slurp(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        let mut tokens = trimmed.split_whitespace();
        let position = tokens
            .next()
            .ok_or_else(|| "empty geometry from slurp".to_string())?;
        let size = tokens
            .next()
            .ok_or_else(|| format!("incomplete geometry from slurp: '{trimmed}'"))?;
        if tokens.next().is_some() {
            return Err(format!("unexpected extra data in geometry: '{trimmed}'"));
        }

        let (x, y) = position
            .split_once(',')
            .ok_or_else(|| format!("missing comma in geometry position: '{position}'"))?;
        let (width, height) = size
            .split_once('x')
            .ok_or_else(|| format!("missing 'x' in geometry size: '{size}'"))?;

        let x = x
            .parse::<i32>()
            .map_err(|_| format!("invalid x coordinate: '{x}'"))?;
        let y = y
            .parse::<i32>()
            .map_err(|_| format!("invalid y coordinate: '{y}'"))?;
        let width = width
            .parse::<u32>()
            .map_err(|_| format!("invalid width: '{width}'"))?;
        let height = height
            .parse::<u32>()
            .map_err(|_| format!("invalid height: '{height}'"))?;

        Self::new(x, y, width, height)
    }

    /// Format for `wf-recorder --geometry`, which expects `"x,y WxH"`.
    pub fn to_wf_arg(self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.width, self.height)
    }

    pub fn left(self) -> i64 {
        i64::from(self.x)
    }

    pub fn top(self) -> i64 {
        i64::from(self.y)
    }

    pub fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    /// Half-open hit test: the right and bottom edges are excluded.
    pub fn contains(self, x: i64, y: i64) -> bool {
        x >= self.left() && x < self.right() && y >= self.top() && y < self.bottom()
    }

    /// Whether `other` lies completely inside this rectangle.
    pub fn contains_rect(self, other: Self) -> bool {
        self.left() <= other.left()
            && self.right() >= other.right()
            && self.top() <= other.top()
            && self.bottom() >= other.bottom()
    }

    /// Intersection of two rectangles, if it has a positive area.
    pub fn intersect(self, other: Self) -> Option<Self> {
        let left = self.left().max(other.left());
        let top = self.top().max(other.top());
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            return None;
        }

        Self::new(
            i32::try_from(left).ok()?,
            i32::try_from(top).ok()?,
            u32::try_from(right - left).ok()?,
            u32::try_from(bottom - top).ok()?,
        )
        .ok()
    }

    /// Shrink width and height down to even values, keeping the top-left
    /// corner fixed. H.264 4:2:0 needs even dimensions; wf-recorder trims odd
    /// pixels from the right/bottom in the same way.
    pub fn snapped_even(self) -> Result<Self, String> {
        let width = self.width & !1;
        let height = self.height & !1;
        if width < 2 || height < 2 {
            return Err(format!(
                "selection {} is too small; choose an area of at least 2x2 logical pixels",
                self.to_wf_arg()
            ));
        }
        Ok(Self {
            x: self.x,
            y: self.y,
            width,
            height,
        })
    }
}

impl fmt::Display for Geometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_wf_arg())
    }
}

/// Compute a monitor's logical rectangle from Hyprland's monitor data.
///
/// Hyprland reports the physical mode in `width`/`height`. Rotated outputs
/// swap those dimensions, then scaling produces the logical layout size
/// (`round(transformed_pixels / scale)`), matching xdg-output and slurp.
pub fn logical_monitor_bounds(
    x: i32,
    y: i32,
    pixel_width: u32,
    pixel_height: u32,
    scale: f64,
    transform: u8,
) -> Result<Geometry, String> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(format!("invalid monitor scale {scale}"));
    }
    if pixel_width == 0 || pixel_height == 0 {
        return Err("monitor has a zero-sized mode".to_string());
    }

    let (transformed_width, transformed_height) = if transform % 2 == 1 {
        (pixel_height, pixel_width)
    } else {
        (pixel_width, pixel_height)
    };
    let logical_width = (f64::from(transformed_width) / scale).round();
    let logical_height = (f64::from(transformed_height) / scale).round();
    if !logical_width.is_finite()
        || !logical_height.is_finite()
        || logical_width < 1.0
        || logical_height < 1.0
        || logical_width > f64::from(i32::MAX)
        || logical_height > f64::from(i32::MAX)
    {
        return Err(format!(
            "computed an invalid logical monitor size from {pixel_width}x{pixel_height} at scale {scale}"
        ));
    }

    Geometry::new(x, y, logical_width as u32, logical_height as u32)
}

/// Validate a slurp region against the active monitors and make it even-sized.
///
/// A region must be wholly contained in one monitor. wf-recorder determines
/// the output from the region itself, so a selection crossing monitor borders
/// cannot be captured reliably.
pub fn validate_region_in_monitors(
    selection: Geometry,
    monitor_bounds: &[Geometry],
) -> Result<Geometry, String> {
    if !monitor_bounds
        .iter()
        .any(|bounds| bounds.contains_rect(selection))
    {
        return Err(format!(
            "selected area {} is outside the active monitors or crosses a monitor boundary. \
             Select a rectangle entirely inside one monitor.",
            selection.to_wf_arg()
        ));
    }
    selection.snapped_even()
}

/// Clip a window rectangle to its monitor and make the result even-sized.
pub fn fit_geometry_to_monitor(
    window: Geometry,
    monitor_bounds: Geometry,
) -> Result<Geometry, String> {
    let clipped = window.intersect(monitor_bounds).ok_or_else(|| {
        format!(
            "window geometry {} is completely outside its monitor",
            window.to_wf_arg()
        )
    })?;
    clipped.snapped_even()
}

/// Validate a full-monitor capture. Full monitors are captured by output name
/// rather than geometry, but the encoded mode still has to be usable by
/// libx264.
pub fn validate_monitor_mode(pixel_width: u32, pixel_height: u32) -> Result<(), String> {
    if pixel_width < 2 || pixel_height < 2 {
        return Err(format!(
            "monitor mode {pixel_width}x{pixel_height} is too small to record"
        ));
    }
    if pixel_width % 2 != 0 || pixel_height % 2 != 0 {
        return Err(format!(
            "monitor mode {pixel_width}x{pixel_height} has odd dimensions; \
             H.264 recording needs even width and height"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(x: i32, y: i32, width: u32, height: u32) -> Geometry {
        Geometry::new(x, y, width, height).unwrap()
    }

    #[test]
    fn parses_slurp_geometry_including_negative_coordinates() {
        assert_eq!(
            g(-10, 20, 640, 360),
            Geometry::parse_slurp("-10,20 640x360").unwrap()
        );
        assert_eq!(
            g(0, 0, 1280, 720),
            Geometry::parse_slurp("  0,0   1280x720 \n").unwrap()
        );
    }

    #[test]
    fn rejects_malformed_geometry() {
        for bad in [
            "",
            "10,20",
            "10 20 640x360",
            "10;20 640x360",
            "10,20 640*360",
            "10,20 0x360",
            "10,20 -640x360",
            "10,20 640x360 extra",
            "not,a 10x10",
        ] {
            assert!(
                Geometry::parse_slurp(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn formats_wf_recorder_argument() {
        assert_eq!(g(-10, 20, 640, 360).to_wf_arg(), "-10,20 640x360");
    }

    #[test]
    fn hit_testing_uses_half_open_edges() {
        let rect = g(100, 50, 200, 100);
        assert!(rect.contains(100, 50));
        assert!(rect.contains(299, 149));
        assert!(!rect.contains(300, 100));
        assert!(!rect.contains(100, 150));
        assert!(!rect.contains(99, 50));
    }

    #[test]
    fn validates_region_inside_one_monitor_and_snaps_even() {
        let monitors = [g(0, 0, 1920, 1080), g(-1280, 0, 1280, 720)];
        // Fully inside the left monitor, with odd dimensions.
        let normalized = validate_region_in_monitors(g(-1000, 100, 501, 301), &monitors).unwrap();
        assert_eq!(normalized, g(-1000, 100, 500, 300));
        // Bounds are inclusive of the far edge.
        let full = validate_region_in_monitors(g(0, 0, 1920, 1080), &monitors).unwrap();
        assert_eq!(full, g(0, 0, 1920, 1080));
    }

    #[test]
    fn rejects_region_outside_or_crossing_monitors() {
        let monitors = [g(0, 0, 1920, 1080)];
        let outside = validate_region_in_monitors(g(1900, 0, 100, 100), &monitors).unwrap_err();
        assert!(outside.contains("outside the active monitors"));
        let crossing = validate_region_in_monitors(g(-10, 0, 100, 100), &monitors).unwrap_err();
        assert!(crossing.contains("crosses a monitor boundary"));
    }

    #[test]
    fn rejects_too_small_after_snapping() {
        let monitors = [g(0, 0, 1920, 1080)];
        let err = validate_region_in_monitors(g(10, 10, 1, 10), &monitors).unwrap_err();
        assert!(err.contains("too small"));
    }

    #[test]
    fn intersects_and_fits_windows() {
        let monitor = g(0, 0, 1920, 1080);
        let clipped = fit_geometry_to_monitor(g(-50, 20, 500, 300), monitor).unwrap();
        assert_eq!(clipped, g(0, 20, 450, 300));
        assert_eq!(
            g(10, 10, 100, 100).intersect(g(50, 50, 100, 100)),
            Some(g(50, 50, 60, 60))
        );
        assert!(fit_geometry_to_monitor(g(2000, 0, 100, 100), monitor).is_err());
    }

    #[test]
    fn computes_logical_monitor_bounds_with_scale_and_rotation() {
        let plain = logical_monitor_bounds(-2560, 0, 2560, 1440, 1.0, 0).unwrap();
        assert_eq!(plain, g(-2560, 0, 2560, 1440));

        // 4K at 200% scale becomes 1920x1080 in logical coordinates.
        let hidpi = logical_monitor_bounds(0, 0, 3840, 2160, 2.0, 0).unwrap();
        assert_eq!(hidpi, g(0, 0, 1920, 1080));

        // 90-degree rotation swaps width and height before scaling.
        let rotated = logical_monitor_bounds(0, 0, 1920, 1080, 2.0, 1).unwrap();
        assert_eq!(rotated, g(0, 0, 540, 960));

        let fractional = logical_monitor_bounds(0, 0, 2560, 1440, 1.5, 0).unwrap();
        assert_eq!(fractional, g(0, 0, 1707, 960));
    }

    #[test]
    fn rejects_bad_monitor_inputs_and_odd_modes() {
        assert!(logical_monitor_bounds(0, 0, 1920, 1080, 0.0, 0).is_err());
        assert!(logical_monitor_bounds(0, 0, 1920, 1080, f64::NAN, 0).is_err());
        assert!(logical_monitor_bounds(0, 0, 0, 1080, 1.0, 0).is_err());

        assert!(validate_monitor_mode(2560, 1440).is_ok());
        assert!(validate_monitor_mode(2561, 1440).is_err());
        assert!(validate_monitor_mode(0, 1440).is_err());
    }
}
