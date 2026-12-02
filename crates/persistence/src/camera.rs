use serde::{Deserialize, Serialize};

use crate::CameraError;

/// Сохраняемые положение и масштаб камеры canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "CameraValues", into = "CameraValues")]
pub struct Camera {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
}

#[derive(Serialize, Deserialize)]
struct CameraValues {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
}

impl Camera {
    /// Создаёт камеру с конечными координатами и положительным масштабом.
    ///
    /// # Errors
    ///
    /// Возвращает [`CameraError`] для NaN, бесконечности или неположительного zoom.
    pub fn new(pan_x: f64, pan_y: f64, zoom: f64) -> Result<Self, CameraError> {
        if !pan_x.is_finite() || !pan_y.is_finite() || !zoom.is_finite() {
            return Err(CameraError::NonFinite);
        }
        if zoom <= 0.0 {
            return Err(CameraError::NonPositiveZoom);
        }
        Ok(Self { pan_x, pan_y, zoom })
    }

    /// Возвращает горизонтальное смещение.
    pub const fn pan_x(self) -> f64 {
        self.pan_x
    }

    /// Возвращает вертикальное смещение.
    pub const fn pan_y(self) -> f64 {
        self.pan_y
    }

    /// Возвращает масштаб.
    pub const fn zoom(self) -> f64 {
        self.zoom
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
        }
    }
}

impl TryFrom<CameraValues> for Camera {
    type Error = CameraError;

    fn try_from(values: CameraValues) -> Result<Self, Self::Error> {
        Self::new(values.pan_x, values.pan_y, values.zoom)
    }
}

impl From<Camera> for CameraValues {
    fn from(camera: Camera) -> Self {
        Self {
            pan_x: camera.pan_x,
            pan_y: camera.pan_y,
            zoom: camera.zoom,
        }
    }
}
