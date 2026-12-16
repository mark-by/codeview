use codeview_model::{DependencyTarget, FileId};

use crate::UnresolvedReference;

use super::{Lookup, path, target};

pub(super) fn relative(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let directory = path::parent(reference.source().path().as_str());
    target(exact(
        lookup,
        reference,
        path::join(directory, reference.specifier()),
    ))
}

pub(super) fn config(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let source = reference.source().path().as_str();
    let specifier = reference.specifier();
    if specifier.is_empty() {
        return Vec::new();
    }
    let file = path::join(path::parent(source), specifier).and_then(|candidate| {
        let candidate = if specifier.strip_suffix(".json").is_some() {
            candidate
        } else {
            path::join(&candidate, "tsconfig.json")?
        };
        (candidate != source)
            .then(|| lookup.file(&candidate))
            .flatten()
    });
    target(file)
}

pub(super) fn html(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let directory = path::parent(reference.source().path().as_str());
    let Some(rooted) = reference.specifier().strip_prefix('/') else {
        return relative(lookup, reference);
    };
    // URL от корня локального web-пакета, а не абсолютный путь на диске.
    let base = path::ancestors(directory)
        .find(|candidate| {
            path::join(candidate, "package.json")
                .is_some_and(|marker| lookup.file(&marker).is_some())
        })
        .unwrap_or(directory);
    target(exact(lookup, reference, path::join(base, rooted)))
}

fn exact(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
    candidate: Option<String>,
) -> Option<FileId> {
    candidate
        .filter(|candidate| candidate != reference.source().path().as_str())
        .and_then(|candidate| lookup.file(&candidate))
}
