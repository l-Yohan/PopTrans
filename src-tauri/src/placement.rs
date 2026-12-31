use serde_json::Value;
use tauri::{PhysicalPosition, WebviewWindow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakePosition {
    Auto,
    Center,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl WakePosition {
    pub fn from_config(config: &Value) -> Self {
        match config.pointer("/general/wakePosition").and_then(Value::as_str) {
            Some("center") => Self::Center,
            Some("topLeft") => Self::TopLeft,
            Some("topRight") => Self::TopRight,
            Some("bottomLeft") => Self::BottomLeft,
            Some("bottomRight") => Self::BottomRight,
            _ => Self::Auto,
        }
    }

    // All coordinates below are physical pixels in the virtual desktop.
    fn origin(
        self,
        (x, y, width, height): (i32, i32, i32, i32),
        (w, h): (i32, i32),
        (cx, cy): (i32, i32),
        scale: f64,
    ) -> (i32, i32) {
        let dx = (width - w).max(0);
        let dy = (height - h).max(0);
        let pad = (16.0 * scale).round() as i32;
        let left = x + pad.min(dx / 2);
        let right = x + dx - pad.min(dx / 2);
        let top = y + pad.min(dy / 2);
        let bottom = y + dy - pad.min(dy / 2);
        match self {
            Self::Center => (x + dx / 2, y + dy / 2),
            Self::TopLeft => (left, top),
            Self::TopRight => (right, top),
            Self::BottomLeft => (left, bottom),
            Self::BottomRight => (right, bottom),
            Self::Auto => {
                let px = if cx + 14 > x + dx { cx - w - 14 } else { cx + 14 };
                let py = if cy + 18 > y + dy { y + dy - 10 } else { cy + 18 };
                (px.clamp(x, x + dx), py.clamp(y, y + dy))
            }
        }
    }

    pub fn place(self, win: &WebviewWindow, near_cursor: bool) {
        let cursor = win.cursor_position().ok();
        if self == Self::Auto && (!near_cursor || cursor.is_none()) {
            let _ = win.center();
            return;
        }
        let monitor = cursor
            .and_then(|p| win.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| win.current_monitor().ok().flatten())
            .or_else(|| win.primary_monitor().ok().flatten());
        let (Some(monitor), Ok(size)) = (monitor, win.outer_size()) else {
            let _ = win.center();
            return;
        };
        let wa = monitor.work_area();
        let scale = monitor.scale_factor();
        let logical = size.to_logical::<f64>(win.scale_factor().unwrap_or(scale));
        let target = logical.to_physical::<u32>(scale);
        let (x, y) = self.origin(
            (wa.position.x, wa.position.y, wa.size.width as i32, wa.size.height as i32),
            (target.width as i32, target.height as i32),
            cursor.map(|p| (p.x as i32, p.y as i32)).unwrap_or_default(),
            scale,
        );
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::WakePosition::*;
    use super::*;
    use serde_json::json;

    #[test]
    fn all_positions_respect_scaled_secondary_monitor_work_area() {
        let area = (-1920, 40, 1920, 1040);
        let pos = |mode: WakePosition| mode.origin(area, (800, 600), (-1100, 360), 1.5);
        assert_eq!(pos(Center), (-1360, 260));
        assert_eq!(pos(TopLeft), (-1896, 64));
        assert_eq!(pos(TopRight), (-824, 64));
        assert_eq!(pos(BottomLeft), (-1896, 456));
        assert_eq!(pos(BottomRight), (-824, 456));
        assert_eq!(pos(Auto), (-1086, 378));
    }

    #[test]
    fn defaults_and_edge_cases_keep_title_bar_reachable() {
        assert_eq!(WakePosition::from_config(&json!({})), Auto);
        assert_eq!(WakePosition::from_config(&json!({"general":{"wakePosition":"bad"}})), Auto);
        let area = (0, 0, 800, 600);
        assert_eq!(Auto.origin(area, (400, 420), (799, 599), 1.), (385, 170));
        for mode in [Center, TopLeft, TopRight, BottomLeft, BottomRight, Auto] {
            assert_eq!(mode.origin(area, (950, 700), (760, 590), 1.), (0, 0));
        }
    }
}
