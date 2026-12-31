#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DragDecision {
    Continue,
    Drop,
    Cancel,
}

pub(crate) fn drag_decision(escape: bool, left_down: bool) -> DragDecision {
    if escape {
        DragDecision::Cancel
    } else if left_down {
        DragDecision::Continue
    } else {
        DragDecision::Drop
    }
}

pub(crate) fn dragged_tiles<'a>(tile: &'a usize, selection: &'a [usize]) -> &'a [usize] {
    if selection.contains(tile) {
        selection
    } else {
        std::slice::from_ref(tile)
    }
}

#[test]
fn escape_takes_precedence_over_release() {
    assert_eq!(drag_decision(false, true), DragDecision::Continue);
    assert_eq!(drag_decision(false, false), DragDecision::Drop);
    assert_eq!(drag_decision(true, true), DragDecision::Cancel);
    assert_eq!(drag_decision(true, false), DragDecision::Cancel);
}

#[test]
fn only_drag_selection_when_it_includes_the_pressed_tile() {
    assert_eq!(dragged_tiles(&3, &[1, 3]), &[1, 3]);
    assert_eq!(dragged_tiles(&2, &[1, 3]), &[2]);
    assert_eq!(dragged_tiles(&2, &[]), &[2]);
}
