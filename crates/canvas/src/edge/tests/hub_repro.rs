use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{ByteSize, FileGraph, FolderId, GraphDelta, NodeId, StaticGraph};
use codeview_model::{
    ByteOffset, DependencyRecord, DependencyTarget, FileId, GraphRevision, RootId, TextRange,
};
use gpui_kit::{Bounds, ContentMask, PaintedPath, point, px, size};

use crate::{
    CanvasDelta, CanvasScene, CanvasState, SourceExcerpt, Viewport, palette::dependency_edge,
};

use super::super::{EdgeInk, PaintRoute};

#[test]
fn fitted_overview_paints_both_competing_hubs_within_the_budget()
-> Result<(), Box<dyn std::error::Error>> {
    let root = RootId::from_uuid(Default::default());
    let mut delta = GraphDelta::default();
    let mut sources = BTreeMap::new();
    let mut state = CanvasState::default();
    for (prefix, repetitions) in [("a", 3), ("z", 1)] {
        state
            .expansion_mut()
            .expand(FolderId::new(root, prefix.parse()?));
        let hub = FileId::new(root, format!("{prefix}/{prefix}_hub.js").parse()?);
        let mut text = String::new();
        let mut records = BTreeMap::new();
        for leaf in 0..40 {
            let name = format!("{prefix}_leaf_{leaf:02}.js");
            let target = FileId::new(root, format!("{prefix}/{name}").parse()?);
            let mut exports = String::new();
            for occurrence in 0..repetitions {
                let binding = format!("v{leaf}_{occurrence}");
                let line = format!("import {{ {binding} }} from './{name}';\n");
                let start = text.len() + line.find("'./").ok_or("import literal")?;
                let range = TextRange::new(
                    ByteOffset::new(u32::try_from(start)?),
                    ByteOffset::new(u32::try_from(start + name.len() + 4)?),
                )?;
                records.insert(
                    u32::try_from(records.len())?,
                    DependencyRecord::new(hub.clone(), name.clone(), range)
                        .with_target(DependencyTarget::Resolved(target.clone())),
                );
                text.push_str(&line);
                use std::fmt::Write as _;
                writeln!(exports, "export const {binding} = {};", leaf + occurrence)?;
            }
            delta.set_file(
                target.clone(),
                FileGraph::new(
                    ByteSize::new(u64::try_from(exports.len())?),
                    BTreeMap::new(),
                ),
            );
            sources.insert(target, Arc::new(SourceExcerpt::new(&exports)));
        }
        delta.set_file(
            hub.clone(),
            FileGraph::new(ByteSize::new(u64::try_from(text.len())?), records),
        );
        sources.insert(hub, Arc::new(SourceExcerpt::new(text.trim_end())));
    }

    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let viewport = Viewport::new(960.0, 1014.0);
    let mut scene = CanvasScene::new(Arc::new(graph), sources, viewport)?;
    assert!(state.camera_mut().zoom_by(0.053_618_62));
    assert!(
        state
            .camera_mut()
            .pan_by(CanvasDelta::new(222.475_95, -2.611_236_6))
    );
    let bounds = Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(viewport.width()), px(viewport.height())),
    );
    let mut painted = [false; 2];
    for limit in [1024, 32] {
        state
            .filters_mut()
            .display_mut()
            .set_ordinary_edge_limit(limit);
        scene.refresh(&state, viewport)?;
        let mut counts = [0; 2];
        let mut best_alpha = [0.0_f32; 2];
        for edge in scene.snapshot().edges() {
            let NodeId::File(source) = edge.source() else {
                return Err("file route".into());
            };
            let side = usize::from(source.path().as_str().starts_with("z/"));
            let count = counts.get_mut(side).ok_or("hub")?;
            *count += 1;
            let mut paths = Vec::new();
            EdgeInk::new(&PaintRoute::canonical(edge), bounds).append(&mut paths);
            for (path, coverage) in paths {
                let mut ink = Vec::new();
                PaintedPath::new(
                    path,
                    1.0,
                    ContentMask { bounds },
                    dependency_edge().opacity(0.75 * coverage).into(),
                )
                .append_to(&mut ink, &mut Vec::new(), &mut Vec::new());
                for path in ink {
                    if let Some(color) = path.color.as_solid() {
                        let alpha = best_alpha.get_mut(side).ok_or("hub")?;
                        *alpha = alpha.max(color.a);
                    }
                }
            }
        }
        println!("limit {limit}: routes {counts:?}; paint max alpha {best_alpha:?}");
        painted = best_alpha.map(|alpha| alpha > 6.0 / 255.0);
        assert!(counts.into_iter().sum::<usize>() <= limit);
    }
    assert_eq!(painted, [true; 2]);
    Ok(())
}
