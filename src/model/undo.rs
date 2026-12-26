use std::collections::VecDeque;

/// 编辑前压入快照，撤销和重做时交换当前状态，无需克隆。
pub struct UndoStack<T> {
    past: VecDeque<T>,
    future: Vec<T>,
    max_depth: usize,
}
impl<T> Default for UndoStack<T> {
    fn default() -> Self {
        Self::new(20)
    }
}
impl<T> UndoStack<T> {
    pub fn new(max_depth: usize) -> Self {
        Self {
            past: VecDeque::new(),
            future: vec![],
            max_depth,
        }
    }
    pub fn push(&mut self, snapshot: T) {
        self.future.clear();
        if self.max_depth == 0 {
            return;
        }
        if self.past.len() == self.max_depth {
            self.past.pop_front();
        }
        self.past.push_back(snapshot);
    }
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
    pub fn undo(&mut self, current: &mut T) -> bool {
        let Some(previous) = self.past.pop_back() else {
            return false;
        };
        self.future.push(std::mem::replace(current, previous));
        true
    }
    pub fn redo(&mut self, current: &mut T) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past.push_back(std::mem::replace(current, next));
        true
    }
}
#[test]
fn history() {
    let mut stack = UndoStack::new(2);
    for i in 1..=3 {
        stack.push(i)
    }
    let mut current = 4;
    assert!(stack.undo(&mut current));
    assert_eq!(current, 3);
    assert!(stack.undo(&mut current));
    assert_eq!(current, 2);
    assert!(!stack.can_undo());
    assert!(stack.redo(&mut current));
    assert_eq!(current, 3);
    stack.push(current);
    assert!(!stack.can_redo());
    let mut disabled = UndoStack::new(0);
    disabled.push(1);
    assert!(!disabled.can_undo());
}
