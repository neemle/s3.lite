//! The heal services of a process state are installed once per state, by the state's own lock.
#![warn(unused_must_use)]
use super::*;

const READERS: usize = 8;

// What one reader on its own thread gets on the first use of the state (inside the runtime: installing starts a task).
fn read_services(runtime: &tokio::runtime::Handle, heal: &HealState) -> (Arc<AllHealState>, Arc<MrfState>) {
    let _inside = runtime.enter();
    (heal.all_heal_state(), heal.mrf_state())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn readers_that_race_on_the_first_use_of_a_state_all_get_the_same_services() {
    let heal = HealState::new();
    let runtime = tokio::runtime::Handle::current();
    let seen: Vec<(Arc<AllHealState>, Arc<MrfState>)> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS).map(|_| scope.spawn(|| read_services(&runtime, &heal))).collect();
        readers.into_iter().map(|reader| reader.join().expect("a reader of the heal services")).collect()
    });
    let (first_state, first_mrf) = &seen[0];
    for (state, mrf) in &seen {
        assert!(Arc::ptr_eq(first_state, state), "every reader of one state gets the one heal state installed for it");
        assert!(Arc::ptr_eq(first_mrf, mrf), "every reader of one state gets the one partial-write queue installed for it");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_state_installs_its_own_services_and_leaves_another_state_alone() {
    let (one, other) = (HealState::new(), HealState::new());
    install_heal_state(&one);

    assert!(other.all_heal_state.is_none(), "installing one state installs nothing in another");
    assert!(!one.all_heal_state.is_none() && !one.background_view.is_none(), "the installed state has its services and the view the metrics read");
    assert!(!Arc::ptr_eq(&one.mrf_state(), &other.mrf_state()), "two states never share a partial-write queue");
}
