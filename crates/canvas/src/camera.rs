use crate::{CanvasPoint, CanvasRect, Viewport};

#[derive(Clone, Copy)]
pub(super) struct FitArea {
    viewport: Viewport,
    width: f32,
}

impl FitArea {
    pub(super) fn new(viewport: Viewport, width_limit: Option<f32>) -> Self {
        let width =
            width_limit.map_or_else(|| viewport.width(), |limit| viewport.width().min(limit));
        Self { viewport, width }
    }
}

/// Двумерное смещение canvas в логических единицах.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CanvasDelta {
    x: f32,
    y: f32,
}

impl CanvasDelta {
    /// Создаёт смещение по горизонтали и вертикали.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Возвращает горизонтальную составляющую.
    pub const fn x(self) -> f32 {
        self.x
    }

    /// Возвращает вертикальную составляющую.
    pub const fn y(self) -> f32 {
        self.y
    }
}

/// Камера canvas: смещение viewport и масштаб мира.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    offset: CanvasDelta,
    zoom: f32,
    maximum_zoom: f32,
}

impl Camera {
    /// Возвращает текущее смещение viewport.
    pub const fn offset(&self) -> CanvasDelta {
        self.offset
    }

    /// Возвращает текущий масштаб; единица соответствует исходному размеру.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    pub(super) const fn maximum_zoom(&self) -> f32 {
        self.maximum_zoom
    }

    /// Устанавливает положительный конечный предел, сохраняя точку под якорем.
    pub fn set_maximum_zoom(&mut self, maximum: f32, anchor: CanvasPoint) -> bool {
        if !maximum.is_finite()
            || maximum <= 0.0
            || maximum.to_bits() == self.maximum_zoom.to_bits()
            || (self.zoom > maximum && !self.zoom_to(anchor, maximum))
        {
            return false;
        }
        self.maximum_zoom = maximum;
        true
    }

    /// Восстанавливает положение, применяя действующий предел вокруг якоря.
    pub fn restore_pose(
        &mut self,
        (offset, zoom): (CanvasDelta, f32),
        anchor: CanvasPoint,
    ) -> bool {
        if !offset.x.is_finite() || !offset.y.is_finite() || !zoom.is_finite() || zoom <= 0.0 {
            return false;
        }
        let mut restored = Self {
            offset,
            zoom,
            maximum_zoom: self.maximum_zoom,
        };
        if zoom > self.maximum_zoom && !restored.zoom_to_maximum(anchor) {
            return false;
        }
        *self = restored;
        true
    }

    /// Смещает камеру и сообщает, было ли применено конечное значение.
    pub fn pan_by(&mut self, delta: CanvasDelta) -> bool {
        let next = CanvasDelta::new(self.offset.x + delta.x, self.offset.y + delta.y);
        if !next.x.is_finite() || !next.y.is_finite() {
            return false;
        }
        self.offset = next;
        true
    }

    /// Умножает масштаб на положительный конечный коэффициент.
    pub fn zoom_by(&mut self, factor: f32) -> bool {
        let Some(next) = self.scaled_zoom(factor) else {
            return false;
        };
        self.zoom = next;
        true
    }

    /// Масштабирует мир вокруг неподвижной точки viewport.
    /// Возвращает `true` для корректного запроса, даже если масштаб не изменился.
    pub fn zoom_at(&mut self, pointer: CanvasPoint, factor: f32) -> bool {
        self.scaled_zoom(factor)
            .is_some_and(|zoom| self.zoom_to(pointer, zoom))
    }

    pub(super) fn zoom_to_maximum(&mut self, anchor: CanvasPoint) -> bool {
        self.zoom_to(anchor, self.maximum_zoom)
    }

    fn scaled_zoom(&self, factor: f32) -> Option<f32> {
        if !factor.is_finite() || factor <= 0.0 {
            return None;
        }
        let zoom = (self.zoom * factor).min(self.maximum_zoom);
        (zoom > 0.0).then_some(zoom)
    }

    fn zoom_to(&mut self, anchor: CanvasPoint, zoom: f32) -> bool {
        if zoom.to_bits() == self.zoom.to_bits() {
            return true;
        }
        let ratio = zoom / self.zoom;
        let offset = CanvasDelta::new(
            (self.offset.x - anchor.x()).mul_add(ratio, anchor.x()),
            (self.offset.y - anchor.y()).mul_add(ratio, anchor.y()),
        );
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return false;
        }
        self.zoom = zoom;
        self.offset = offset;
        true
    }

    /// Вмещает переданные мировые границы в реальный viewport с полем 32 px.
    pub fn fit_to(&mut self, content: CanvasRect, viewport: Viewport) -> bool {
        self.fit_in(content, FitArea::new(viewport, None))
    }

    pub(super) fn fit_in(&mut self, content: CanvasRect, area: FitArea) -> bool {
        if content.width() <= 0.0 || content.height() <= 0.0 {
            return false;
        }
        let viewport = area.viewport;
        let available_width = (area.width - 64.0).max(1.0);
        let available_height = (viewport.height() - 64.0).max(1.0);
        let zoom = (available_width / content.width())
            .min(available_height / content.height())
            .min(self.maximum_zoom);
        let center = content.center();
        let offset = CanvasDelta::new(
            center.x().mul_add(-zoom, viewport.width() * 0.5),
            center.y().mul_add(-zoom, viewport.height() * 0.5),
        );
        if zoom <= 0.0 || !offset.x.is_finite() || !offset.y.is_finite() {
            return false;
        }
        self.zoom = zoom;
        self.offset = offset;
        true
    }

    /// Вмещает содержимое в исходный viewport без изменения graph или layout.
    pub fn fit(&mut self) {
        self.offset = CanvasDelta::default();
        self.zoom = 1.0_f32.min(self.maximum_zoom);
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            offset: CanvasDelta::default(),
            zoom: 1.0,
            maximum_zoom: 16.0,
        }
    }
}
