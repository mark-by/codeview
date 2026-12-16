use codeview_layout::Rect;

use crate::Camera;

/// Точка в логических пикселях подготовленного canvas.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CanvasPoint {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl CanvasPoint {
    /// Создаёт точку в координатах viewport.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Горизонтальная координата.
    pub const fn x(self) -> f32 {
        self.x
    }

    /// Вертикальная координата.
    pub const fn y(self) -> f32 {
        self.y
    }
}

/// Прямоугольник в координатах подготовленного viewport.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CanvasRect {
    pub(crate) origin: CanvasPoint,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl CanvasRect {
    /// Создаёт прямоугольник по левому верхнему углу и размеру.
    pub const fn new(origin: CanvasPoint, width: f32, height: f32) -> Self {
        Self {
            origin,
            width,
            height,
        }
    }

    /// Строит нормализованный прямоугольник между двумя точками.
    pub fn between(first: CanvasPoint, second: CanvasPoint) -> Self {
        let origin = CanvasPoint::new(first.x.min(second.x), first.y.min(second.y));
        Self::new(
            origin,
            (first.x - second.x).abs(),
            (first.y - second.y).abs(),
        )
    }

    /// Левая верхняя точка.
    pub const fn origin(self) -> CanvasPoint {
        self.origin
    }

    /// Ширина в логических пикселях.
    pub const fn width(self) -> f32 {
        self.width
    }

    /// Высота в логических пикселях.
    pub const fn height(self) -> f32 {
        self.height
    }

    /// Правая координата.
    pub fn right(self) -> f32 {
        self.origin.x + self.width
    }

    /// Нижняя координата.
    pub fn bottom(self) -> f32 {
        self.origin.y + self.height
    }

    /// Центр прямоугольника.
    pub fn center(self) -> CanvasPoint {
        CanvasPoint::new(
            self.width.mul_add(0.5, self.origin.x),
            self.height.mul_add(0.5, self.origin.y),
        )
    }

    /// Проверяет включение точки, включая левую и верхнюю границы.
    pub fn contains(self, point: CanvasPoint) -> bool {
        self.origin.x <= point.x
            && point.x <= self.right()
            && self.origin.y <= point.y
            && point.y <= self.bottom()
    }

    /// Проверяет пересечение без вычисления объединённого прямоугольника.
    pub fn intersects(self, other: Self) -> bool {
        self.origin.x <= other.right()
            && other.origin.x <= self.right()
            && self.origin.y <= other.bottom()
            && other.origin.y <= self.bottom()
    }

    /// Возвращает наименьший прямоугольник, содержащий оба входа.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let first = CanvasPoint::new(
            self.origin.x.min(other.origin.x),
            self.origin.y.min(other.origin.y),
        );
        let second = CanvasPoint::new(
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        );
        Self::between(first, second)
    }

    pub(crate) fn from_layout(rect: Rect, camera: &Camera) -> Self {
        Self::from_world(rect).to_screen(camera)
    }

    pub(crate) const fn from_world(rect: Rect) -> Self {
        Self::new(
            CanvasPoint::new(to_pixels(rect.x()), to_pixels(rect.y())),
            to_pixels(rect.width()),
            to_pixels(rect.height()),
        )
    }

    pub(crate) fn to_screen(self, camera: &Camera) -> Self {
        let zoom = camera.zoom();
        let offset = camera.offset();
        Self::new(
            CanvasPoint::new(
                self.origin.x.mul_add(zoom, offset.x()),
                self.origin.y.mul_add(zoom, offset.y()),
            ),
            self.width * zoom,
            self.height * zoom,
        )
    }

    pub(crate) fn to_world(self, camera: &Camera) -> Self {
        let zoom = camera.zoom();
        let offset = camera.offset();
        Self::new(
            CanvasPoint::new(
                (self.origin.x - offset.x()) / zoom,
                (self.origin.y - offset.y()) / zoom,
            ),
            self.width / zoom,
            self.height / zoom,
        )
    }
}

/// Размер реальной области рисования в логических пикселях.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Viewport {
    /// Создаёт viewport с неотрицательными размерами.
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            width: width.max(0.0),
            height: height.max(0.0),
        }
    }

    /// Ширина области рисования.
    pub const fn width(self) -> f32 {
        self.width
    }

    /// Высота области рисования.
    pub const fn height(self) -> f32 {
        self.height
    }

    pub(crate) fn bounds(self) -> CanvasRect {
        CanvasRect::new(CanvasPoint::default(), self.width, self.height)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Геометрия GPUI использует f32; не конечные значения исключены layout"
)]
const fn to_pixels(value: f64) -> f32 {
    value as f32
}
