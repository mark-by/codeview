use std::sync::{Arc, LazyLock, Weak};

use futures::{FutureExt as _, channel::oneshot};
use parking_lot::Mutex;
use smallvec::SmallVec;

use super::{Bundles, EdgeGeometry};
use crate::canvas::index::PendingBand;

const FAR_ZOOM: f32 = 0.125;
const CELL_PX: f64 = 2.0;
const INLINE_ROUTES: usize = 1024;
static WORKER: LazyLock<Result<rayon::ThreadPool, rayon::ThreadPoolBuildError>> =
    LazyLock::new(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .thread_name(|_| "canvas-bundles".into())
            .build()
    });

pub(in crate::canvas::index) enum Band {
    Plain,
    Ready(Arc<Bundles>),
    Pending(PendingBand),
}

#[derive(Debug)]
struct Request {
    band: u32,
    signal: oneshot::Sender<()>,
    receipt: PendingBand,
}

#[derive(Debug, Default)]
struct State {
    ready: SmallVec<[(u32, Arc<Bundles>); 2]>,
    wanted: Option<Request>,
    scheduled: bool,
}

impl State {
    fn request(&mut self, band: u32) -> (PendingBand, bool) {
        if let Some(request) = &self.wanted
            && request.band == band
        {
            return (request.receipt.clone(), false);
        }
        let (signal, receiver) = oneshot::channel();
        let receipt = receiver.shared();
        self.wanted = Some(Request {
            band,
            signal,
            receipt: receipt.clone(),
        });
        (receipt, !std::mem::replace(&mut self.scheduled, true))
    }

    fn install(&mut self, band: u32, bundles: Arc<Bundles>) -> Option<Arc<Bundles>> {
        let evicted = (self.ready.len() == 2).then(|| self.ready.remove(0).1);
        self.ready.push((band, bundles));
        evicted
    }
}

#[derive(Debug, Default)]
pub(in crate::canvas::index) struct Cache(Arc<Mutex<State>>);

impl Cache {
    pub(in crate::canvas::index) fn cancel(&self) {
        self.0.lock().wanted = None;
    }

    pub(in crate::canvas::index) fn at(&self, zoom: f32, edges: &Arc<[EdgeGeometry]>) -> Band {
        if zoom >= FAR_ZOOM || edges.len() < 2 {
            self.cancel();
            return Band::Plain;
        }
        let exponent = zoom.log2().ceil();
        let band = exponent.to_bits();
        let mut state = self.0.lock();
        if let Some(index) = state
            .ready
            .iter()
            .find(|(b, _)| *b == band)
            .map(|(_, v)| Arc::clone(v))
        {
            state.wanted = None;
            return Band::Ready(index);
        }
        if edges.len() <= INLINE_ROUTES {
            let Some(built) = Bundles::build(edges, scale(band), || true) else {
                return Band::Plain;
            };
            let index = Arc::new(built);
            drop(state.install(band, Arc::clone(&index)));
            return Band::Ready(index);
        }
        let Ok(worker) = &*WORKER else {
            return Band::Plain;
        };
        let (receipt, start) = state.request(band);
        drop(state);
        if start {
            let state = Arc::downgrade(&self.0);
            let edges = Arc::downgrade(edges);
            worker.spawn(move || build_latest(&state, &edges));
        }
        Band::Pending(receipt)
    }
}

fn scale(band: u32) -> f64 {
    f64::from(f32::from_bits(band)).exp2() / CELL_PX
}

fn build_latest(cache: &Weak<Mutex<State>>, edges: &Weak<[EdgeGeometry]>) {
    while let (Some(state), Some(edges)) = (cache.upgrade(), edges.upgrade()) {
        let (band, receipt) = {
            let mut state = state.lock();
            let Some(request) = &state.wanted else {
                state.scheduled = false;
                return;
            };
            let pending = (request.band, request.receipt.clone());
            drop(state);
            pending
        };
        drop(state);
        let matches = |s: &State| {
            s.wanted
                .as_ref()
                .is_some_and(|r| r.receipt.ptr_eq(&receipt))
        };
        let built = Bundles::build(&edges, scale(band), || {
            cache.upgrade().is_some_and(|state| matches(&state.lock()))
        });
        if let (Some(built), Some(state)) = (built, cache.upgrade()) {
            let mut state = state.lock();
            if matches(&state)
                && let Some(request) = state.wanted.take()
            {
                let old = state.install(band, Arc::new(built));
                drop(state);
                if request.signal.send(()).is_err() {
                    tracing::trace!("готовый индекс больше не ожидается");
                }
                drop(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::State;

    #[test]
    fn repeated_requests_share_one_job_and_supersession_wakes_old_waiters() {
        let mut state = State::default();
        let (first, start) = state.request(1);
        assert!(start);
        let (same, start) = state.request(1);
        assert!(!start);
        assert!(first.ptr_eq(&same));
        let (next, start) = state.request(2);
        assert!(!start);
        assert!(!next.ptr_eq(&first));
        assert!(futures::executor::block_on(first).is_err());
        drop(state);
        assert!(futures::executor::block_on(next).is_err());
    }
}
