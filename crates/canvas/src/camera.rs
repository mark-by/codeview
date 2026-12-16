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
}

impl Camera {
    pub(crate) const MAX_ZOOM: f32 = 16.0;

    /// Возвращает текущее смещение viewport.
    pub const fn offset(&self) -> CanvasDelta {
        self.offset
    }

    /// Возвращает текущий масштаб; единица соответствует исходному размеру.
    pub const fn zoom(&self) -> f32 {
        self.zoom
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
        let next = self.zoom * factor;
        if !factor.is_finite() || factor <= 0.0 || !next.is_finite() || next <= 0.0 {
            return false;
        }
        self.zoom = next;
        true
    }

    /// Масштабирует мир вокруг неподвижной точки viewport.
    pub fn zoom_at(&mut self, pointer: CanvasPoint, factor: f32) -> bool {
        let previous = self.zoom;
        if !self.zoom_by(factor) {
            return false;
        }
        let ratio = self.zoom / previous;
        self.offset = CanvasDelta::new(
            (self.offset.x - pointer.x()).mul_add(ratio, pointer.x()),
            (self.offset.y - pointer.y()).mul_add(ratio, pointer.y()),
        );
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
            .min(Self::MAX_ZOOM);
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
        *self = Self::default();
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            offset: CanvasDelta::default(),
            zoom: 1.0,
        }
    }
}
