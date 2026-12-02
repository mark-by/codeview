use std::{process::Command, time::Duration};

use codeview_workspace::RevisionSnapshot;

use crate::BenchResult;

pub(super) struct Metrics {
    max_observed_rss_kb: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Measurement<'a> {
    pub(super) phase: &'a str,
    pub(super) elapsed: Duration,
    pub(super) snapshot: &'a RevisionSnapshot,
    pub(super) local_edges: Option<usize>,
}

impl Metrics {
    pub(super) const fn new() -> Self {
        Self {
            max_observed_rss_kb: 0,
        }
    }

    #[expect(
        clippy::print_stdout,
        reason = "бенчмарк выводит машинно-читаемые raw measurements"
    )]
    pub(super) fn record(&mut self, measurement: Measurement<'_>) -> BenchResult<()> {
        let Measurement {
            phase,
            elapsed,
            snapshot,
            local_edges,
        } = measurement;
        let rss = current_rss_kb()?;
        self.max_observed_rss_kb = self.max_observed_rss_kb.max(rss);
        println!(
            "measurement phase={phase} elapsed_ms={} rss_kb={rss} source_snapshot_entries={} graph_files={} distinct_local_edges={} tree_rects={} cache_loaded={} cache_stored={} failures={}",
            elapsed.as_millis(),
            snapshot.source().len(),
            snapshot.graph().files().len(),
            local_edges.map_or_else(|| "not_audited".to_owned(), |edges| edges.to_string()),
            snapshot.tree_map().rects().len(),
            snapshot.cache_report().loaded(),
            snapshot.cache_report().stored(),
            snapshot.failures().len(),
        );
        Ok(())
    }

    #[expect(
        clippy::print_stdout,
        reason = "бенчмарк выводит машинно-читаемый итоговый RSS counter"
    )]
    pub(super) fn finish(mut self) -> BenchResult<()> {
        let rss = current_rss_kb()?;
        self.max_observed_rss_kb = self.max_observed_rss_kb.max(rss);
        println!(
            "memory final_rss_kb={rss} max_observed_rss_kb={}",
            self.max_observed_rss_kb
        );
        Ok(())
    }
}

fn current_rss_kb() -> BenchResult<u64> {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()?;
    if !output.status.success() {
        return Err(crate::invalid("ps не смог прочитать RSS текущего процесса"));
    }
    let text = String::from_utf8(output.stdout)?;
    text.trim()
        .parse::<u64>()
        .map_err(|error| crate::invalid(format!("некорректный RSS от ps: {error}")))
}
