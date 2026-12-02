/// Размер в целых координатах холста на входе алгоритмов.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    width: u32,
    height: u32,
}

impl Extent {
    /// Задаёт ширину и высоту в единицах холста.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub(super) fn dimensions(self) -> Dimensions {
        Dimensions::new(f64::from(self.width), f64::from(self.height))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Dimensions {
    pub(super) width: f64,
    pub(super) height: f64,
}

impl Dimensions {
    pub(super) const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// Прямоугольник в координатах холста.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Rect {
    x: f64,
    y: f64,
    size: Dimensions,
}

impl Rect {
    pub(super) const fn new(x: f64, y: f64, size: Dimensions) -> Self {
        Self { x, y, size }
    }

    /// Горизонтальная координата левой границы.
    pub const fn x(self) -> f64 {
        self.x
    }

    /// Вертикальная координата верхней границы.
    pub const fn y(self) -> f64 {
        self.y
    }

    /// Ширина прямоугольника.
    pub const fn width(self) -> f64 {
        self.size.width
    }

    /// Высота прямоугольника.
    pub const fn height(self) -> f64 {
        self.size.height
    }

    pub(super) fn translated(self, parent: Self) -> Self {
        Self::new(self.x + parent.x, self.y + parent.y, self.size)
    }
}
