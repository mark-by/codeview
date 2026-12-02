use tokio_util::sync::CancellationToken;

/// Монотонное поколение сканирования с общим cancellation token.
#[derive(Debug, Clone)]
pub struct ScanGeneration {
    id: u64,
    token: CancellationToken,
}

impl ScanGeneration {
    pub(crate) const fn new(id: u64, token: CancellationToken) -> Self {
        Self { id, token }
    }

    /// Возвращает монотонный номер поколения внутри одного tracker.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Запрашивает отмену; уже выполненный filesystem read не прерывается.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// Сообщает, была ли запрошена отмена этого поколения.
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}
