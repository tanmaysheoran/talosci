use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rayon::prelude::*;

use super::*;

pub(super) fn is_recorded(error: &TalosError) -> bool {
    match error.storage_failure() {
        Some(failure) => failure.recorded(),
        None => error.to_string().contains("the change was recorded"),
    }
}

pub(super) fn assert_fault(error: &TalosError) {
    let code = match (error.storage_failure(), error) {
        (Some(failure), _) => failure.os_code(),
        (None, TalosError::Io(error)) => error.raw_os_error(),
        _ => None,
    };
    assert!(
        code == Some(EIO) || is_recorded(error),
        "unexpected failure: {error}"
    );
}

pub(super) fn failing<T>(
    base: &Path,
    event: Event,
    skip: usize,
    matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    run: impl FnOnce() -> Result<T>,
) -> (TalosError, Vec<Record>) {
    let trace = Trace::install(base);
    trace.nth(event, skip, Action::Fail(EIO), matches);
    let Err(error) = run() else {
        panic!("{event:?} failure was not reported");
    };
    assert_fault(&error);
    (error, trace.take())
}

pub(super) fn traced<T>(base: &Path, run: impl FnOnce() -> Result<T>) -> (T, Vec<Record>) {
    let trace = Trace::install(base);
    let output = run().unwrap();
    (output, trace.take())
}

pub(super) fn first(records: &[Record], event: Event) -> usize {
    records
        .iter()
        .position(|record| record.event == event)
        .unwrap_or_else(|| panic!("{event:?} did not happen"))
}

pub(super) fn synced_before(records: &[Record], dir: &Path, used: Event) -> bool {
    records[..first(records, used)].iter().any(|record| {
        record.event == Event::SyncDirectory
            && record.path == dir
            && record.outcome == Outcome::Succeeded
    })
}

pub(super) fn refuses_unconfirmed<T>(site: &Site, file: PathBuf, run: impl FnOnce() -> Result<T>) {
    failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        move |path| path == file,
        run,
    );
}

/// Reports whether `dir` was synced at a moment when `holds` was true.
pub(super) fn synced_while(
    site: &Site,
    dir: &Path,
    holds: impl Fn() -> bool + Send + Sync + 'static,
    run: impl FnOnce(&Trace),
) -> bool {
    let seen = Arc::new(AtomicBool::new(false));
    let trace = Trace::install(&site.base());
    let (flag, dir) = (seen.clone(), dir.to_path_buf());
    trace.always(
        Event::SyncDirectory,
        Action::After(Arc::new(move || {
            flag.fetch_or(holds(), Ordering::SeqCst);
        })),
        move |path| path == dir,
    );
    run(&trace);
    seen.load(Ordering::SeqCst)
}

/// Fails every persistence step of `run` in turn, each on a freshly prepared site.
pub(super) fn sweep(
    prepare: impl Fn() -> Site + Sync,
    run: impl Fn(&Site) -> Result<()> + Sync,
    check: impl Fn(&Site, &TalosError, &[Record]) + Sync,
) {
    let template = prepare();
    let sample = template.copy();
    let ((), records) = traced(&sample.base(), || run(&sample));
    let steps = records
        .iter()
        .filter(|record| record.outcome == Outcome::Entered)
        .count();
    assert!(steps > 0, "the operation has no persistence steps");
    (0..steps).into_par_iter().for_each(|step| {
        let site = template.copy();
        let trace = Trace::install(&site.base());
        trace.step(step, Action::Fail(EIO));
        let outcome = run(&site);
        let records = trace.take();
        drop(trace);
        let injected = records
            .iter()
            .find(|record| record.outcome == Outcome::Failed(Some(EIO)));
        match (outcome, injected) {
            (Err(error), Some(_)) => {
                assert_fault(&error);
                check(&site, &error, &records);
            }
            (Ok(()), None) => {}
            (Ok(()), Some(record)) => panic!("step {step} was ignored: {record:?}"),
            (Err(error), None) => panic!("step {step} failed without a fault: {error}"),
        }
    });
}
