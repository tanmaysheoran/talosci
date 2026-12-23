use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, ThreadId};
use std::time::Duration;

use super::{Event, StoragePhase};
use crate::error::TalosError;

const HANDSHAKE: Duration = Duration::from_secs(30);

static SESSIONS: RwLock<Vec<Arc<Session>>> = RwLock::new(Vec::new());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Entered,
    Succeeded,
    Failed(Option<i32>),
}

#[derive(Debug, Clone)]
pub(crate) struct Record {
    pub(crate) event: Event,
    pub(crate) path: PathBuf,
    pub(crate) outcome: Outcome,
    pub(crate) writer: ThreadId,
}

#[derive(Clone)]
pub(crate) enum Action {
    Fail(i32),
    LoseResponse,
    After(Arc<dyn Fn() + Send + Sync>),
}

type Matcher = Box<dyn Fn(&Path) -> bool + Send + Sync>;

struct Rule {
    event: Option<Event>,
    matches: Matcher,
    skip: usize,
    repeat: bool,
    action: Action,
}

struct Session {
    roots: [PathBuf; 2],
    records: Mutex<Vec<Record>>,
    rules: Mutex<Vec<Rule>>,
    gates: Mutex<Vec<Arc<Gate>>>,
}

#[derive(Default)]
struct GateState {
    reached: bool,
    released: bool,
}

#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl Gate {
    fn arrive(&self) {
        let mut state = self.state.lock().unwrap();
        state.reached = true;
        self.changed.notify_all();
        let _released = self
            .changed
            .wait_timeout_while(state, HANDSHAKE, |state| !state.released)
            .unwrap();
    }

    pub(crate) fn wait_reached(&self) {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, HANDSHAKE, |state| !state.reached)
            .unwrap();
        assert!(state.reached, "traced writer never reached its gate");
    }

    pub(crate) fn release(&self) {
        self.state.lock().unwrap().released = true;
        self.changed.notify_all();
    }
}

impl Session {
    fn covers(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }

    fn record(&self, event: Event, path: &Path, outcome: Outcome) {
        self.records.lock().unwrap().push(Record {
            event,
            path: path.to_path_buf(),
            outcome,
            writer: thread::current().id(),
        });
    }

    fn directive(&self, event: Event, path: &Path) -> Option<Action> {
        let mut rules = self.rules.lock().unwrap();
        let position = rules.iter().position(|rule| {
            rule.event.is_none_or(|expected| expected == event) && (rule.matches)(path)
        })?;
        if rules[position].skip > 0 {
            rules[position].skip -= 1;
            return None;
        }
        if rules[position].repeat {
            return Some(rules[position].action.clone());
        }
        Some(rules.remove(position).action)
    }
}

pub(crate) struct Trace(Arc<Session>);

impl Trace {
    pub(crate) fn install(root: &Path) -> Self {
        let session = Arc::new(Session {
            roots: [root.to_path_buf(), root.canonicalize().unwrap()],
            records: Mutex::default(),
            rules: Mutex::default(),
            gates: Mutex::default(),
        });
        SESSIONS.write().unwrap().push(session.clone());
        Self(session)
    }

    fn rule(
        &self,
        event: impl Into<Option<Event>>,
        skip: usize,
        repeat: bool,
        action: Action,
        matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) {
        self.0.rules.lock().unwrap().push(Rule {
            event: event.into(),
            matches: Box::new(matches),
            skip,
            repeat,
            action,
        });
    }

    pub(crate) fn once(
        &self,
        event: Event,
        action: Action,
        matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) {
        self.rule(event, 0, false, action, matches);
    }

    pub(crate) fn nth(
        &self,
        event: Event,
        skip: usize,
        action: Action,
        matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) {
        self.rule(event, skip, false, action, matches);
    }

    pub(crate) fn step(&self, skip: usize, action: Action) {
        self.rule(None, skip, false, action, |_| true);
    }

    pub(crate) fn always(
        &self,
        event: Event,
        action: Action,
        matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) {
        self.rule(event, 0, true, action, matches);
    }

    pub(crate) fn pause(
        &self,
        event: Event,
        matches: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) -> Arc<Gate> {
        let gate = Arc::<Gate>::default();
        self.0.gates.lock().unwrap().push(gate.clone());
        let arriving = gate.clone();
        self.once(
            event,
            Action::After(Arc::new(move || arriving.arrive())),
            matches,
        );
        gate
    }

    pub(crate) fn clear_rules(&self) {
        self.0.rules.lock().unwrap().clear();
    }

    pub(crate) fn take(&self) -> Vec<Record> {
        std::mem::take(&mut *self.0.records.lock().unwrap())
    }

    pub(crate) fn records(&self) -> Vec<Record> {
        self.0.records.lock().unwrap().clone()
    }

    pub(crate) fn observer(&self) -> impl Fn() -> Vec<Record> + Send + Sync + 'static {
        let session = self.0.clone();
        move || session.records.lock().unwrap().clone()
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        for gate in self.0.gates.lock().unwrap().iter() {
            gate.release();
        }
        SESSIONS
            .write()
            .unwrap()
            .retain(|session| !Arc::ptr_eq(session, &self.0));
    }
}

pub(super) fn observe<T>(
    event: Event,
    path: &Path,
    run: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let session = SESSIONS
        .read()
        .unwrap()
        .iter()
        .rev()
        .find(|session| session.covers(path))
        .cloned();
    let Some(session) = session else {
        return run();
    };
    session.record(event, path, Outcome::Entered);
    let directive = session.directive(event, path);
    let outcome = match directive {
        Some(Action::Fail(code)) => Err(io::Error::from_raw_os_error(code)),
        _ => run(),
    };
    session.record(
        event,
        path,
        match &outcome {
            Ok(_) => Outcome::Succeeded,
            Err(error) => Outcome::Failed(error.raw_os_error()),
        },
    );
    match directive {
        Some(Action::After(act)) if outcome.is_ok() => act(),
        Some(Action::LoseResponse) if outcome.is_ok() => {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "response lost after completion",
            ))
        }
        _ => {}
    }
    outcome
}

pub(crate) fn failed_write(kind: io::ErrorKind) -> TalosError {
    super::failure(
        StoragePhase::WriteTemp,
        Path::new("file"),
        false,
        kind.into(),
    )
}
