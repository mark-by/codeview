//! Воспроизводимый benchmark полного workspace pipeline на изолированном fixture.

use std::error::Error;
pub use workspace_pipeline::main;

type BenchResult<T> = Result<T, Box<dyn Error>>;

fn invalid(message: impl Into<String>) -> Box<dyn Error> {
    std::io::Error::other(message.into()).into()
}

#[path = "workspace_pipeline"]
mod workspace_pipeline {
    mod audit;
    mod fixture;
    mod metrics;
    mod phases;

    use super::{BenchResult, invalid};
    use std::{path::Path, time::Duration};

    use codeview_persistence::AppDirectories;
    use fixture::Scale;
    use metrics::Metrics;
    use phases::Benchmark;

    /// Запускает бенчмарк и проверяет граф после каждого этапа.
    ///
    /// # Errors
    /// Возвращает ошибку запуска, измерения или проверки графа.
    pub fn main() -> BenchResult<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(execute())
    }

    #[expect(
        clippy::print_stdout,
        reason = "бенчмарк выводит подтверждённые счётчики сгенерированного fixture"
    )]
    async fn execute() -> BenchResult<()> {
        let scale = Scale::mandatory();
        let limit = timeout_from_env()?;
        let temp = tempfile::TempDir::new()?;
        ensure_outside_repository(temp.path())?;
        let root = temp.path().join("project");
        let directories = AppDirectories::from_roots(
            &temp.path().join("application-support"),
            &temp.path().join("cache"),
        );

        print_configuration(&temp, scale, limit);
        let started = std::time::Instant::now();
        let audit = fixture::generate(&root, scale)?;
        println!(
            "generated source_files={} source_loc={} auxiliary_manifests={} generation_ms={}",
            audit.source_files,
            audit.source_lines,
            audit.manifests,
            started.elapsed().as_millis()
        );

        let workspace_files = fixture::checked_count(audit.source_files, audit.manifests)?;
        let mut metrics = Metrics::new();
        Benchmark {
            root: &root,
            directories: &directories,
            scale,
            workspace_files,
            limit,
            metrics: &mut metrics,
        }
        .execute()
        .await?;
        metrics.finish()
    }

    fn timeout_from_env() -> BenchResult<Duration> {
        let seconds = match std::env::var("CODEVIEW_BENCH_TIMEOUT_SECS") {
            Ok(value) => value.parse::<u64>()?,
            Err(std::env::VarError::NotPresent) => 600,
            Err(error) => return Err(error.into()),
        };
        if seconds == 0 {
            return Err(invalid(
                "CODEVIEW_BENCH_TIMEOUT_SECS должен быть больше нуля",
            ));
        }
        Ok(Duration::from_secs(seconds))
    }

    fn ensure_outside_repository(temp: &Path) -> BenchResult<()> {
        let repository = std::fs::canonicalize(".")?;
        let temporary = std::fs::canonicalize(temp)?;
        if temporary.starts_with(repository) {
            return Err(invalid("временный fixture попал внутрь репозитория"));
        }
        Ok(())
    }

    #[expect(
        clippy::print_stdout,
        reason = "бенчмарк выводит воспроизводимую конфигурацию и raw measurements"
    )]
    fn print_configuration(temp: &tempfile::TempDir, scale: Scale, limit: Duration) {
        println!(
            "configuration scale_files={} lines_per_file={} edges_per_file={} timeout_secs={} temp_root={} os={} arch={}",
            scale.files,
            scale.lines_per_file,
            scale.edges_per_file,
            limit.as_secs(),
            temp.path().display(),
            std::env::consts::OS,
            std::env::consts::ARCH,
        );
    }
}
