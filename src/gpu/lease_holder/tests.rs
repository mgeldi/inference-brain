//! The attribution of the board's processes to the lease holder they belong to, over a process
//! tree the test writes (`ParentOf`): no test here reads the process table of the machine, except
//! the one that starts its own child.
use super::*;
use std::collections::HashMap;

/// A process table as a list of `(process, parent)`; a process that is not in it has no readable
/// parent, as one that is gone has none.
struct Tree(HashMap<u32, u32>);

impl Tree {
    fn of(edges: &[(u32, u32)]) -> Self {
        Self(edges.iter().copied().collect())
    }
}

impl ParentOf for Tree {
    fn parent_of(&self, pid: Pid) -> Option<Pid> {
        self.0.get(&pid.get()).copied().map(Pid::from)
    }
}

fn owner(holder: &str, pid: u32) -> LeaseOwner {
    LeaseOwner {
        holder: holder.to_owned(),
        pid: Pid::from(pid),
        start_time: None,
    }
}

fn who<'a>(pid: u32, owners: &'a [LeaseOwner], tree: &Tree) -> Option<&'a str> {
    holder_of(Pid::from(pid), owners, tree)
}

/// The coordinator 100 of a speech and language bundle: the engine is a grandchild (a launcher in
/// between), the speech process a child. 7 is the desktop's compositor, a child of `init`.
fn bundle() -> Tree {
    Tree::of(&[
        (110, 100),
        (111, 110),
        (120, 100),
        (100, 50),
        (50, 1),
        (7, 1),
    ])
}

#[test]
fn the_holders_own_process_belongs_to_it() {
    assert_eq!(
        who(100, &[owner("jarvis-brain", 100)], &bundle()),
        Some("jarvis-brain")
    );
}

#[test]
fn a_child_and_a_grandchild_belong_to_the_holder_their_coordinator_took_the_lease_for() {
    let owners = [owner("jarvis-brain", 100)];

    assert_eq!(who(120, &owners, &bundle()), Some("jarvis-brain"));
    assert_eq!(who(111, &owners, &bundle()), Some("jarvis-brain"));
}

#[test]
fn an_unrelated_process_belongs_to_nobody() {
    let owners = [owner("jarvis-brain", 100)];

    assert_eq!(who(7, &owners, &bundle()), None);
    // The coordinator's own parent is not part of the bundle.
    assert_eq!(who(50, &owners, &bundle()), None);
}

#[test]
fn a_process_with_a_broken_chain_belongs_to_nobody() {
    // 30 names parent 31, and nothing is known of 31: the chain cannot be followed to a holder.
    let tree = Tree::of(&[(30, 31)]);

    assert_eq!(who(30, &[owner("jarvis-brain", 100)], &tree), None);
    // A process the table does not list at all.
    assert_eq!(who(99, &[owner("jarvis-brain", 100)], &tree), None);
}

#[test]
fn a_cycle_of_parents_ends_with_nobody() {
    let tree = Tree::of(&[(10, 11), (11, 12), (12, 10), (13, 13)]);
    let owners = [owner("jarvis-brain", 100)];

    assert_eq!(who(10, &owners, &tree), None);
    assert_eq!(who(13, &owners, &tree), None);
}

#[test]
fn a_cycle_through_the_holder_still_finds_it_first() {
    let tree = Tree::of(&[(10, 100), (100, 10)]);

    assert_eq!(who(10, &[owner("loop", 100)], &tree), Some("loop"));
}

#[test]
fn the_walk_stops_at_init_and_never_attributes_to_it() {
    // A process that lost its parent is a child of 1; a "holder" with PID 1 does not own it.
    let tree = Tree::of(&[(7, 1)]);

    assert_eq!(who(7, &[owner("init-like", 1)], &tree), None);
}

#[test]
fn the_walk_is_bounded() {
    // A chain of MAX_HOPS parents above the process reaches the holder; one more does not.
    let chain = |length: u32| -> Tree {
        Tree::of(
            &(0..length)
                .map(|level| (1000 + level, 1001 + level))
                .collect::<Vec<_>>(),
        )
    };
    let hops = u32::try_from(MAX_HOPS).unwrap();
    let owners = [owner("far", 1000 + hops)];

    assert_eq!(who(1000, &owners, &chain(hops)), Some("far"));
    let owners = [owner("too far", 1001 + hops)];
    assert_eq!(who(1000, &owners, &chain(hops + 2)), None);
}

#[test]
fn the_nearest_holder_on_the_chain_wins() {
    // The launcher 110 borrowed on its own, below the coordinator 100.
    let owners = [owner("outer", 100), owner("inner", 110)];

    assert_eq!(who(111, &owners, &bundle()), Some("inner"));
    assert_eq!(who(120, &owners, &bundle()), Some("outer"));
}

#[test]
fn two_holders_keep_their_own_children() {
    let tree = Tree::of(&[(110, 100), (210, 200), (100, 1), (200, 1)]);
    let owners = [owner("a", 100), owner("b", 200)];

    assert_eq!(who(110, &owners, &tree), Some("a"));
    assert_eq!(who(210, &owners, &tree), Some("b"));
}

#[cfg(unix)]
mod board {
    use super::*;
    use crate::units::Mib;
    use serde_json::Value;

    /// A board that lists the engine (111), the speech process (120), the compositor (7), the
    /// coordinator itself (100, holding nothing but listed) and the model's own worker (300).
    fn board(model_pid: Option<u32>) -> GpuDto {
        let sample = crate::platform::gpu::nvml::NvmlSample {
            index: 0,
            name: "Synthetic test GPU".to_owned(),
            gpu_util: 0,
            mem_util: 0,
            mem_total_mib: Mib::from(32_768),
            mem_used_mib: Mib::from(30_000),
            mem_free_mib: Mib::from(2_768),
            temperature_c: 40,
            power_draw_w: 50.0,
            power_limit_w: 200.0,
            graphics_clock_mhz: None,
            memory_clock_mhz: None,
            throttle_mask: None,
            energy_mj: None,
            processes: vec![
                (Pid::from(111), Mib::from(21_268)),
                (Pid::from(120), Mib::from(5_686)),
                (Pid::from(7), Mib::from(512)),
                (Pid::from(300), Mib::from(2_000)),
            ],
        };
        crate::gpu::nvml_snapshot_dto(sample, model_pid.map(Pid::from), None)
    }

    fn holders_of(gpu: &mut GpuDto) -> Vec<(u32, Option<String>)> {
        gpu.processes_mut()
            .unwrap()
            .iter()
            .map(|process| (process.pid.get(), process.lease_holder.clone()))
            .collect()
    }

    #[test]
    fn the_borrowers_children_are_marked_and_the_rest_is_not() {
        let mut gpu = board(None);

        attribute(&mut gpu, &[owner("jarvis-brain", 100)], &bundle());

        let jarvis = Some("jarvis-brain".to_owned());
        assert_eq!(
            holders_of(&mut gpu),
            vec![(111, jarvis.clone()), (120, jarvis), (300, None), (7, None)]
        );
    }

    #[test]
    fn a_process_of_the_model_is_never_a_borrowers() {
        // The model's worker 300 is a child of the coordinator by chance of how the daemon was
        // started: it is the daemon's, not the loan's.
        let tree = Tree::of(&[(300, 100), (111, 100)]);
        let mut gpu = board(Some(300));

        attribute(&mut gpu, &[owner("jarvis-brain", 100)], &tree);

        assert_eq!(
            holders_of(&mut gpu),
            vec![
                (111, Some("jarvis-brain".to_owned())),
                (120, None),
                (300, None),
                (7, None)
            ]
        );
    }

    #[test]
    fn with_no_lease_nothing_is_marked_and_the_document_gains_no_key() {
        let mut gpu = board(None);

        attribute(&mut gpu, &[], &bundle());

        assert!(
            holders_of(&mut gpu)
                .iter()
                .all(|(_, holder)| holder.is_none())
        );
        let text = crate::protocol::to_json(&gpu);
        assert!(!text.contains("lease_holder"), "{text}");
    }

    #[test]
    fn the_key_is_written_after_is_model_for_a_process_that_has_a_holder() {
        let mut gpu = board(None);
        attribute(&mut gpu, &[owner("jarvis-brain", 100)], &bundle());

        let document: Value = serde_json::from_str(&crate::protocol::to_json(&gpu)).unwrap();

        let processes = document["processes"].as_array().unwrap();
        let engine = processes
            .iter()
            .find(|process| process["pid"] == 111)
            .unwrap();
        assert_eq!(engine["lease_holder"], "jarvis-brain");
        let keys: Vec<&str> = engine
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["pid", "name", "used_mib", "is_model", "lease_holder"]
        );
        let compositor = processes
            .iter()
            .find(|process| process["pid"] == 7)
            .unwrap();
        assert!(compositor.get("lease_holder").is_none());
    }

    #[test]
    fn a_board_that_is_not_a_board_is_left_alone() {
        let mut gpu = GpuDto::pending();

        attribute(&mut gpu, &[owner("jarvis-brain", 100)], &bundle());

        assert_eq!(gpu, GpuDto::pending());
    }

    /// The machine's own table, over a child this test started: the lease was taken under this
    /// process, so its child is the loan. A holder whose recorded start time is not the process's
    /// is a reused PID and owns nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_child_of_the_holder_is_marked_and_a_reused_pid_owns_nothing() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let me = Pid::from(std::process::id());
        let listed = || -> GpuDto {
            let mut gpu = board(None);
            let process = gpu.processes_mut().unwrap().first_mut().unwrap();
            process.pid = Pid::from(child.id());
            gpu
        };
        let born = crate::platform::process::birth(me);
        let live = LeaseOwner {
            holder: "test-coordinator".to_owned(),
            pid: me,
            start_time: born,
        };
        let reused = LeaseOwner {
            start_time: born.map(|start| start + 1),
            ..live.clone()
        };

        let mut marked = listed();
        mark_borrowers(&mut marked, &[live]);
        let mut unmarked = listed();
        mark_borrowers(&mut unmarked, &[reused]);

        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(
            holders_of(&mut marked)[0].1.as_deref(),
            Some("test-coordinator")
        );
        assert_eq!(holders_of(&mut unmarked)[0].1, None);
    }
}
