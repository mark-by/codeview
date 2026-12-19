use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use codeview_persistence::AppDirectories;
use gpui_kit::{App, Global};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::SessionTarget;
use crate::app::managed_server::Dotnet;

#[derive(Default)]
struct SdkOperations(BTreeMap<PathBuf, SdkOrder>);

impl Global for SdkOperations {}

#[derive(Default)]
struct SdkOrder {
    latest: CancellationToken,
    writes: Arc<Mutex<()>>,
}

fn order<'a>(directories: &AppDirectories, cx: &'a mut App) -> &'a mut SdkOrder {
    cx.default_global::<SdkOperations>()
        .0
        .entry(directories.application_support_dir().to_owned())
        .or_default()
}

pub(super) fn profile_writes(directories: &AppDirectories, cx: &mut App) -> Arc<Mutex<()>> {
    Arc::clone(&order(directories, cx).writes)
}

#[derive(Clone)]
pub(in crate::app) struct SdkRequest {
    cancel: CancellationToken,
    writes: Arc<Mutex<()>>,
}

impl SdkRequest {
    pub(in crate::app) fn begin(directories: &AppDirectories, cx: &mut App) -> Self {
        let order = order(directories, cx);
        order.latest.cancel();
        order.latest = CancellationToken::new();
        Self {
            cancel: order.latest.clone(),
            writes: Arc::clone(&order.writes),
        }
    }

    pub(in crate::app) fn superseded(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub(in crate::app) async fn commit(
        &self,
        (directories, targets): (&AppDirectories, &[SessionTarget]),
        path: Option<&Path>,
    ) -> anyhow::Result<()> {
        // Запись и обновление профилей образуют одну операцию для всех редакторов.
        let _commit = self.writes.lock().await;
        anyhow::ensure!(
            !self.superseded(),
            "A newer .NET SDK action replaced this request."
        );
        Dotnet::save_selection(directories, path)?;
        for (root, _, lsp) in targets {
            if let Err(error) = lsp.set_next_dotnet(path.map(Path::to_owned)).await {
                tracing::warn!(%error, ?root, "Не удалось обновить путь dotnet для проекта");
            }
        }
        Ok(())
    }
}
