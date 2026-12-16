//! A snapshot maker made ahead runs below normal priority on two processors (bug report #747).

use ppo_dolphin::instance::{hold_maker_back, pick_maker_processors, MAKER_PROCESSORS};

#[test]
fn picks_every_other_processor_from_the_last() {
    assert_eq!(pick_maker_processors(&(0..16).collect::<Vec<_>>(), 2), vec![13, 15]);
    assert_eq!(pick_maker_processors(&[0, 1, 2, 3], 3), vec![1, 2, 3]);
    assert_eq!(pick_maker_processors(&[4, 5, 9], 2), vec![4, 9]);
}

#[test]
fn keeps_them_all_when_there_are_no_more() {
    assert_eq!(pick_maker_processors(&[0, 1], 2), vec![0, 1]);
    assert_eq!(pick_maker_processors(&[3], 2), vec![3]);
    assert_eq!(pick_maker_processors(&[], 2), Vec::<usize>::new());
}

#[cfg(windows)]
#[tokio::test]
async fn a_maker_runs_below_normal_on_two_processors() {
    use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};
    use windows_sys::Win32::System::Threading::{GetPriorityClass, GetProcessAffinityMask, BELOW_NORMAL_PRIORITY_CLASS};
    let options = NodeSpawnOptions { stdio: [NodeStdio::Ignore; 3], windows_hide: true, ..Default::default() };
    let stand_in = env!("CARGO_BIN_EXE_ppo-dolphin-stand-in");
    let child = node_spawn::spawn(stand_in, &["--sleep".into(), "60000".into(), "--".into()], &options).unwrap();
    hold_maker_back(&child);
    let (mut process, mut system) = (0usize, 0usize);
    // SAFETY: the child's handle, open while `child` lives.
    let (got, class) = unsafe { (GetProcessAffinityMask(child.raw_handle() as _, &mut process, &mut system), GetPriorityClass(child.raw_handle() as _)) };
    child.killer().kill();
    assert_ne!(got, 0);
    assert_eq!(class, BELOW_NORMAL_PRIORITY_CLASS);
    assert_eq!(process.count_ones() as usize, MAKER_PROCESSORS.min(system.count_ones() as usize), "{process:#x} of {system:#x}");
}
