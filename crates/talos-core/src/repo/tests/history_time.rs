use super::*;

struct History {
    _dir: tempfile::TempDir,
    repo: TalosRepo,
}

impl History {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(dir.path(), true).unwrap();
        Self { _dir: dir, repo }
    }

    fn snapshot(&self, message: &str, timestamp: &str, parents: &[Hash]) -> Hash {
        let snap = Snapshot {
            obj_type: "snapshot".into(),
            parents: parents.to_vec(),
            tree_id: self.repo.objects.put(&Tree::new(vec![])).unwrap(),
            derivations: vec![],
            gate_summary: GateSummary::default(),
            author: "Priya <priya@example.com>".into(),
            actor_type: ActorType::Human,
            timestamp: timestamp.into(),
            message: message.into(),
            tags: vec![],
        };
        let id = self.repo.objects.put(&snap).unwrap();
        self.repo.index.insert_snapshot(&id, &snap).unwrap();
        id
    }

    fn list(&self, tip: Hash, limit: usize, since: Option<&str>) -> Vec<String> {
        self.repo
            .log_since(Some(&tip.to_hex()), limit, since)
            .unwrap()
            .into_iter()
            .map(|entry| entry.message)
            .collect()
    }

    fn mixed(&self) -> Hash {
        let base = self.snapshot("base", "2026-12-20T00:00:00+00:00", &[]);
        let pune = self.snapshot("pune", "2026-12-24T14:30:00+05:30", &[base]);
        let seattle = self.snapshot("seattle", "2026-12-24T02:00:00-08:00", &[base]);
        self.snapshot("merge", "2026-12-24T12:00:00+00:00", &[seattle, pune])
    }
}

#[test]
fn mixed_offsets_follow_their_instants() {
    let history = History::new();
    let tip = history.mixed();
    assert_eq!(
        history.list(tip, 0, None),
        ["merge", "seattle", "pune", "base"]
    );
}

#[test]
fn equivalent_cutoffs_select_the_same_history() {
    let history = History::new();
    let tip = history.mixed();
    for since in [
        "2026-12-24T09:30:00Z",
        "2026-12-24T15:00:00+05:30",
        "2026-12-24T01:30:00-08:00",
        "2026-12-24T09:30",
    ] {
        assert_eq!(
            history.list(tip, 0, Some(since)),
            ["merge", "seattle"],
            "{since}"
        );
    }
    assert!(history.repo.log_since(None, 0, Some("soon")).is_err());
}

#[test]
fn a_date_starts_at_utc_midnight_on_both_sides_of_the_boundary() {
    let history = History::new();
    let before = history.snapshot("before", "2026-12-24T05:29:59+05:30", &[]);
    let at = history.snapshot("at", "2026-12-24T05:30:00+05:30", &[before]);
    let tip = history.snapshot("after", "2026-12-23T16:00:01-08:00", &[at]);
    assert_eq!(history.list(tip, 0, Some("2026-12-24")), ["after", "at"]);
}

#[test]
fn a_repeated_local_hour_keeps_its_order() {
    let history = History::new();
    let first = history.snapshot("daylight", "2026-11-01T01:45:00-07:00", &[]);
    let tip = history.snapshot("standard", "2026-11-01T01:15:00-08:00", &[first]);
    assert_eq!(history.list(tip, 0, None), ["standard", "daylight"]);
    assert_eq!(
        history.list(tip, 0, Some("2026-11-01T01:00:00-08:00")),
        ["standard"]
    );
}

#[test]
fn a_child_stays_above_its_parent_when_its_clock_was_slow() {
    let history = History::new();
    let base = history.snapshot("base", "2026-12-24T12:00:00+00:00", &[]);
    let slow = history.snapshot("slow", "2020-01-01T00:00:00+00:00", &[base]);
    let tip = history.snapshot("tip", "2026-12-24T13:00:00+00:00", &[slow]);
    assert_eq!(history.list(tip, 0, None), ["tip", "slow", "base"]);
    assert_eq!(history.list(tip, 1, None), ["tip"]);
    assert_eq!(history.list(tip, 0, Some("2026-12-24")), ["tip", "base"]);
}

#[test]
fn a_limit_keeps_the_newest_snapshots_across_branches() {
    let history = History::new();
    let old = history.snapshot("old", "2026-12-01T00:00:00+00:00", &[]);
    let mut recent = old;
    for day in 10..14 {
        let stamp = format!("2026-12-{day}T00:00:00+00:00");
        recent = history.snapshot(&format!("day {day}"), &stamp, &[recent]);
    }
    let stale = history.snapshot("stale", "2026-12-02T00:00:00+00:00", &[old]);
    let tip = history.snapshot("tip", "2026-12-20T00:00:00+00:00", &[stale, recent]);
    assert_eq!(history.list(tip, 3, None), ["tip", "day 13", "day 12"]);
}

#[test]
fn a_limit_never_reads_history_beyond_the_last_entry() {
    let history = History::new();
    let base = history.snapshot("base", "2026-12-01T00:00:00+00:00", &[]);
    let tip = history.snapshot("tip", "2026-12-02T00:00:00+00:00", &[base]);
    fs::remove_file(history.repo.objects.object_path(&base)).unwrap();
    assert_eq!(history.list(tip, 1, None), ["tip"]);
    assert!(history.repo.log(Some(&tip.to_hex()), 2).is_err());
}

#[test]
fn unreadable_stamps_sort_last_and_never_match_a_cutoff() {
    let history = History::new();
    let base = history.snapshot("base", "2026-12-01T00:00:00+00:00", &[]);
    let odd = history.snapshot("odd", "last tuesday", &[base]);
    let good = history.snapshot("good", "2026-12-02T00:00:00+00:00", &[base]);
    let tip = history.snapshot("tip", "2026-12-03T00:00:00+00:00", &[odd, good]);
    assert_eq!(history.list(tip, 0, None), ["tip", "good", "base", "odd"]);
    assert_eq!(
        history.list(tip, 0, Some("2026-01-01")),
        ["tip", "good", "base"]
    );
}

#[test]
fn equal_instants_keep_parent_order() {
    let history = History::new();
    let left = history.snapshot("left", "2026-12-24T14:30:00+05:30", &[]);
    let right = history.snapshot("right", "2026-12-24T09:00:00+00:00", &[]);
    for (parents, expected) in [([left, right], "left"), ([right, left], "right")] {
        let tip = history.snapshot("tip", "2026-12-25T00:00:00+00:00", &parents);
        assert_eq!(history.list(tip, 0, None)[1], expected);
    }
}

#[test]
fn a_shared_offset_changes_only_the_recorded_text() {
    let mut history = History::new();
    let commit = |history: &History, text: &str| {
        fs::write(history.repo.root().join("a.txt"), text).unwrap();
        let repo = &history.repo;
        repo.add(&["a.txt".into()], &AddOptions::default()).unwrap();
        let id = repo
            .commit(text, Some("Priya"), ActorType::Human, vec![], None, vec![])
            .unwrap();
        repo.get_snapshot(&id.to_hex()).unwrap().1.timestamp
    };
    assert!(commit(&history, "one").ends_with("+00:00"));
    history.repo.set_author_offset(330).unwrap();
    assert!(commit(&history, "two").ends_with("+05:30"));
    let order: Vec<_> = history.repo.log(None, 0).unwrap();
    assert_eq!(
        order.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
        ["two", "one"]
    );
    for minutes in [-841, 841, i32::MAX, i32::MIN + 1] {
        assert!(history.repo.set_author_offset(minutes).is_err());
    }
}

#[test]
fn own_commits_record_the_local_offset_until_it_is_switched_off() {
    let mut history = History::new();
    let key = "history.record_offset";
    let own = history.repo.effective_author();
    let local = chrono::Local::now().offset().to_string();
    assert!(history.repo.records_offset());
    assert!(!history
        .repo
        .config_list(false)
        .unwrap()
        .contains_key("history.record_offset"));
    assert!(history.repo.author_timestamp(&own).ends_with(&local));
    assert!(history
        .repo
        .author_timestamp("Someone Else")
        .ends_with("+00:00"));

    history.repo.config_set(key, "false", false).unwrap();
    assert!(!history.repo.records_offset());
    assert!(history.repo.author_timestamp(&own).ends_with("+00:00"));
    assert_eq!(history.repo.config_list(false).unwrap()[key], "false");
    assert!(history.repo.config_set(key, "maybe", false).is_err());
    assert!(history.repo.config_unset(key, false).unwrap());
    assert!(history.repo.records_offset());

    let config = history.repo.common_dir.join(CONFIG_FILE);
    fs::write(config, "history = 3").unwrap();
    assert!(!history.repo.records_offset());
}
