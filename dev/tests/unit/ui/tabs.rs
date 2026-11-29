use super::*;

fn list(n: usize) -> (TabList<usize>, Vec<TabId>) {
    let mut list = TabList::new(0);
    for i in 1..n {
        list.add(i);
    }
    let ids = list.iter().map(|t| t.0).collect();
    (list, ids)
}

fn order(list: &TabList<usize>) -> Vec<usize> {
    list.iter().map(|t| *t.1).collect()
}

#[test]
fn add_appends_selects_and_never_reuses_ids() {
    let (mut list, ids) = list(3);
    list.select(ids[0]);
    let new = list.add(3);
    assert_eq!((order(&list), list.active_id()), (vec![0, 1, 2, 3], new));
    list.close(new);
    assert_ne!(list.add(4), new);
}

#[test]
fn closing_the_active_tab_selects_the_right_neighbour_else_the_left() {
    let (mut list, ids) = list(3);
    list.select(ids[1]);
    assert_eq!(list.close(ids[1]), Close::Removed(1));
    assert_eq!(list.active_id(), ids[2]);
    list.close(ids[2]);
    assert_eq!(list.active_id(), ids[0]);
}

#[test]
fn closing_another_tab_keeps_the_active_one() {
    let (mut list, ids) = list(4);
    list.select(ids[2]);
    list.close(ids[0]);
    list.close(ids[3]);
    assert_eq!(list.active_id(), ids[2]);
}

#[test]
fn the_last_tab_stays_and_unknown_ids_do_nothing() {
    let (mut list, ids) = list(2);
    list.close(ids[1]);
    assert_eq!(list.close(ids[1]), Close::Unknown);
    list.select(ids[1]);
    assert_eq!(list.close(ids[0]), Close::Last);
    assert_eq!(order(&list), [0]);
}

#[test]
fn others_and_right_of() {
    let (mut list, ids) = list(4);
    assert_eq!(list.others(ids[1]), [ids[0], ids[2], ids[3]]);
    assert_eq!(list.right_of(ids[1]), [ids[2], ids[3]]);
    assert!(list.right_of(ids[3]).is_empty());
    for id in list.right_of(ids[1]) {
        list.close(id);
    }
    assert_eq!(list.active_id(), ids[1]);
}

#[test]
fn closing_others_in_order_ends_on_the_kept_tab() {
    for active in 0..4 {
        let (mut list, ids) = list(4);
        list.select(ids[active]);
        for id in list.others(ids[1]) {
            list.close(id);
        }
        assert_eq!((order(&list), list.active_id()), (vec![1], ids[1]));
    }
}

#[test]
fn cycle_wraps() {
    let (mut list, ids) = list(3);
    list.cycle(true);
    assert_eq!(list.active_id(), ids[0]);
    list.cycle(false);
    assert_eq!(list.active_id(), ids[2]);
}

#[test]
fn reorder_keeps_the_active_tab() {
    let (mut list, ids) = list(4);
    list.select(ids[1]);
    list.move_to(ids[0], 2);
    assert_eq!(order(&list), [1, 2, 0, 3]);
    list.move_to(ids[1], 99);
    assert_eq!((order(&list), list.active_id()), (vec![2, 0, 3, 1], ids[1]));
}
