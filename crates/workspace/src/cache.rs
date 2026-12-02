use std::collections::{BTreeMap, BTreeSet};

use codeview_model::{ContentHash, DependencyRecord, FileId};
use codeview_persistence::{AnalysisFingerprints, CacheKey, DerivedCache, PersistenceError};
use codeview_source::{SourceFile, SourceSnapshot};
use serde::{Deserialize, Serialize};

use crate::{CacheReport, WorkspaceFailure, WorkspaceFailureKind};

#[derive(Debug, Serialize, Deserialize)]
struct CachedDocument {
    dependencies: Vec<DependencyRecord>,
}

pub(crate) struct CacheOutcome<'a> {
    pub(crate) report: &'a mut CacheReport,
    pub(crate) failures: &'a mut Vec<WorkspaceFailure>,
}

pub(crate) struct CacheContext<'a> {
    cache: &'a DerivedCache,
    snapshot: &'a SourceSnapshot,
    configuration: ContentHash,
}

impl<'a> CacheContext<'a> {
    pub(crate) fn new(cache: &'a DerivedCache, snapshot: &'a SourceSnapshot) -> Self {
        let configuration = configuration_hash(snapshot);
        Self {
            cache,
            snapshot,
            configuration,
        }
    }

    pub(crate) fn load(
        &self,
        changed: &BTreeSet<FileId>,
        outcome: &mut CacheOutcome<'_>,
    ) -> BTreeMap<FileId, Vec<DependencyRecord>> {
        let mut loaded = BTreeMap::new();
        for id in changed {
            let Some(source) = self.snapshot.get(id.path()) else {
                continue;
            };
            match self.read(id, source) {
                Ok(Some(dependencies)) => {
                    outcome.report.record_loaded();
                    loaded.insert(id.clone(), dependencies);
                }
                Ok(None) => {}
                Err(error) => outcome.failures.push(persistence_failure(Some(id), &error)),
            }
        }
        loaded
    }

    pub(crate) fn store(
        &self,
        documents: &BTreeMap<FileId, Vec<DependencyRecord>>,
        outcome: &mut CacheOutcome<'_>,
    ) {
        let writer = match self.cache.begin_writer() {
            Ok(writer) => writer,
            Err(error) => {
                outcome.failures.push(persistence_failure(None, &error));
                return;
            }
        };
        for (id, dependencies) in documents {
            let Some(source) = self.snapshot.get(id.path()) else {
                continue;
            };
            let value = CachedDocument {
                dependencies: dependencies.clone(),
            };
            match writer.write_generation(&self.key(id, source), &value) {
                Ok(_) => outcome.report.record_stored(),
                Err(error) => outcome.failures.push(persistence_failure(Some(id), &error)),
            }
        }
    }

    fn read(
        &self,
        id: &FileId,
        source: &SourceFile,
    ) -> Result<Option<Vec<DependencyRecord>>, PersistenceError> {
        let cached = self
            .cache
            .load_generation::<CachedDocument>(&self.key(id, source))?;
        Ok(cached.and_then(|cached| {
            let dependencies = cached.into_value().dependencies;
            dependencies
                .iter()
                .all(|dependency| dependency.source() == id)
                .then_some(dependencies)
        }))
    }

    const fn key(&self, id: &FileId, source: &SourceFile) -> CacheKey {
        CacheKey::new(
            id.root(),
            AnalysisFingerprints::new(1, 1)
                .with_extraction(1)
                .with_resolver(1),
            source.revision().content_hash(),
        )
        .with_project_configuration(self.configuration)
    }
}

fn configuration_hash(snapshot: &SourceSnapshot) -> ContentHash {
    let mut hasher = blake3::Hasher::new();
    for file in snapshot.files() {
        let path = file.metadata().id().path().as_str();
        if is_project_configuration(path) {
            hasher.update(path.as_bytes());
            hasher.update(&[0]);
            hasher.update(file.content());
            hasher.update(&[0xff]);
        }
    }
    ContentHash::from_bytes(*hasher.finalize().as_bytes())
}

fn is_project_configuration(path: &str) -> bool {
    matches!(
        path.rsplit('/').next(),
        Some(
            "Cargo.toml"
                | "go.mod"
                | "pyproject.toml"
                | "tsconfig.json"
                | "jsconfig.json"
                | "package.json"
        )
    ) || path.ends_with(".csproj")
}

fn persistence_failure(file: Option<&FileId>, error: &PersistenceError) -> WorkspaceFailure {
    WorkspaceFailure::new(
        file.cloned(),
        WorkspaceFailureKind::Persistence,
        error.to_string(),
    )
}
