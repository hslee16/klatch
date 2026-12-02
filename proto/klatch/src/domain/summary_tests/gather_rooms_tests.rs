//! Which rooms a summary reads and how it counts the rest.

use super::*;

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("room-{i}")).collect()
}

#[test]
fn eight_readable_rooms_list_four_and_count_four_more_after_four_reads() {
    let reads = std::cell::Cell::new(0);
    let g = gather(names(8), |n| {
        reads.set(reads.get() + 1);
        Ok::<_, ()>(room(n))
    });
    assert_eq!((g.rooms.len(), g.more, g.not_shown), (SUMMARY_ROOMS, 4, 0));
    assert_eq!(
        reads.get(),
        SUMMARY_ROOMS,
        "more rooms were read than are listed"
    );
}

#[test]
fn five_thousand_rooms_cost_a_bounded_number_of_reads_and_count_exactly() {
    let reads = std::cell::Cell::new(0);
    let g = gather(names(5000), |n| {
        reads.set(reads.get() + 1);
        Ok::<_, ()>(room(n))
    });
    assert_eq!(
        (g.rooms.len(), g.more, g.not_shown),
        (SUMMARY_ROOMS, 4996, 0)
    );
    assert_eq!(reads.get(), SUMMARY_ROOMS);
    // refused rooms are bounded too, and every room is counted once
    let reads = std::cell::Cell::new(0);
    let g = gather(names(5000), |_| {
        reads.set(reads.get() + 1);
        Err::<SummaryRoom, _>(())
    });
    assert!(reads.get() <= SUMMARY_READS, "{} reads", reads.get());
    assert_eq!(g.rooms.len() + g.more + g.not_shown, 5000);
    assert_eq!(g.not_shown, reads.get());
}

#[test]
fn dm_and_ask_rooms_are_never_read_and_are_counted_not_shown() {
    let reads = std::cell::RefCell::new(Vec::new());
    let g = gather(vec!["lobby".into(), "ask-3".into(), "dm.a.b".into()], |n| {
        reads.borrow_mut().push(n.to_string());
        Ok::<_, ()>(room(n))
    });
    assert_eq!(*reads.borrow(), ["lobby"]);
    assert_eq!((g.rooms.len(), g.more, g.not_shown), (1, 0, 2));
}
