//! Метрики полностью раскрытой сцены при единичном масштабе.
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use codeview_canvas::{
    Camera, CanvasRect, CanvasScene, CanvasState, RenderNode, RenderSnapshot, SourceExcerpt,
    Viewport,
};
use codeview_graph::{NodeId, ProjectionOptions};
use codeview_persistence::AppDirectories;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator, WorkspaceStatus};
use sha2::{Digest as _, Sha256};

#[tokio::main]
async fn main() -> Result<()> {
    let roots = std::env::args_os().skip(1).map(PathBuf::from);
    ensure!(roots.len() > 0, "Укажите хотя бы один каталог проекта.");
    for root in roots {
        let root = root.canonicalize()?;
        let name = root.file_name().context("У корня нет имени")?;
        let snapshot = load(&root).await?;
        let (scene, edges) = layout(&snapshot)?;
        let failures = snapshot.failures().len();
        report(&name.to_string_lossy(), scene.snapshot(), (edges, failures))?;
    }
    Ok(())
}

async fn load(root: &Path) -> Result<Arc<RevisionSnapshot>> {
    let storage = tempfile::tempdir()?;
    let data = storage.path().join("data");
    let cache = storage.path().join("cache");
    let dirs = AppDirectories::from_roots(&data, &cache);
    let coordinator = WorkspaceCoordinator::open(root, &dirs).await?;
    let result = coordinator.wait_for_idle().await;
    coordinator.shutdown().await?;
    let snapshot = result?;
    ensure!(
        matches!(
            snapshot.status(),
            WorkspaceStatus::Ready { .. } | WorkspaceStatus::Partial { .. }
        ),
        "Не удалось построить граф проекта."
    );
    Ok(snapshot)
}

fn layout(snapshot: &RevisionSnapshot) -> Result<(CanvasScene, usize)> {
    let graph = snapshot.graph().static_graph()?;
    let mut state = CanvasState::default();
    let edges = {
        // Проекция учитывает все связи раскладки до применения лимита отрисовки.
        let projection = graph.project(&ProjectionOptions::default());
        for id in projection.nodes().keys() {
            if let NodeId::Folder(folder) = id {
                state.expansion_mut().expand(folder.clone());
            }
        }
        projection.edges().count()
    };
    let sources = snapshot
        .source()
        .files()
        .filter_map(|source| {
            let file = source.metadata().id();
            let text = std::str::from_utf8(source.content()).ok()?;
            let excerpt = SourceExcerpt::for_path(text, file.path().as_str());
            Some((file.clone(), Arc::new(excerpt)))
        })
        .collect();
    let viewport = Viewport::new(1500.0, 900.0);
    let mut scene = CanvasScene::new(graph, sources, viewport)?;
    scene.refresh(&state, viewport)?;
    // Границы охватывают всю раскладку, но кадр содержит только видимые узлы.
    let bounds = scene.snapshot().content();
    scene.refresh(&state, Viewport::new(bounds.right(), bounds.bottom()))?;
    Ok((scene, edges))
}

fn report(name: &str, frame: &RenderSnapshot, counts: (usize, usize)) -> Result<()> {
    let (edges, failures) = counts;
    let bounds = frame.content();
    let mut camera = Camera::default();
    ensure!(
        camera.fit_to(bounds, Viewport::new(1500.0, 900.0)),
        "Нет геометрии для проекта {name}."
    );
    let nodes = frame.nodes();
    let width = bounds.width();
    let height = bounds.height();
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "project={name} failures={failures} nodes={} edges={edges} width={width} height={height} \
         aspect={:.6} fit_1500x900={:.8} sibling_overlaps={} sha256={}",
        nodes.len(),
        width / height,
        camera.zoom(),
        sibling_overlaps(nodes),
        coordinate_digest(nodes),
    )?;
    for node in nodes {
        let NodeId::Folder(folder) = node.id() else {
            continue;
        };
        if folder.parent().is_some() {
            continue;
        }
        let rect = node.bounds();
        let center = rect.center();
        writeln!(
            out,
            "  folder={} width={} height={} center=({},{})",
            folder.path().as_str(),
            rect.width(),
            rect.height(),
            center.x(),
            center.y(),
        )?;
    }
    Ok(())
}

fn sibling_overlaps(nodes: &[RenderNode]) -> usize {
    let mut groups = BTreeMap::new();
    for node in nodes {
        groups
            .entry(node.id().parent())
            .or_insert_with(Vec::new)
            .push(node.bounds());
    }
    let mut count = 0_usize;
    for siblings in groups.values_mut() {
        siblings.sort_unstable_by(|a, b| a.origin().x().total_cmp(&b.origin().x()));
        let mut active = Vec::<CanvasRect>::new();
        for rect in siblings {
            // Касание границ не даёт общей площади.
            active.retain(|other| other.right() > rect.origin().x());
            let overlaps = active
                .iter()
                .filter(|other| {
                    other.bottom() > rect.origin().y() && other.origin().y() < rect.bottom()
                })
                .count();
            count = count.saturating_add(overlaps);
            active.push(*rect);
        }
    }
    count
}

fn coordinate_digest(nodes: &[RenderNode]) -> String {
    // Кадр упорядочен по глубине и идентификатору. UUID корня меняется при запуске.
    let mut digest = Sha256::new();
    for node in nodes {
        let (kind, path) = match node.id() {
            NodeId::File(file) => (b'f', file.path()),
            NodeId::Folder(folder) => (b'd', folder.path()),
        };
        digest.update([kind]);
        digest.update(path.as_str().as_bytes());
        digest.update([0]);
        let rect = node.bounds();
        let origin = rect.origin();
        for value in [origin.x(), origin.y(), rect.width(), rect.height()] {
            digest.update(value.to_le_bytes());
        }
    }
    format!("{:x}", digest.finalize())
}
