//! Keeps a list of elements in step with a changing choice of rows.

/// Changes `old` into `new` by removing and inserting single keys.
///
/// Both lists are ascending. `remove` and `insert` are told the position of
/// each change at the time it happens, so that models can follow. Rows that
/// stay are not touched: Slint keeps their elements, with images and text that
/// are already on the GPU.
pub fn sync(
    old: &mut Vec<u32>,
    new: &[u32],
    mut remove: impl FnMut(usize),
    mut insert: impl FnMut(usize, u32),
) {
    for row in (0..old.len()).rev() {
        if new.binary_search(&old[row]).is_err() {
            old.remove(row);
            remove(row);
        }
    }
    for (row, &key) in new.iter().enumerate() {
        if old.get(row) != Some(&key) {
            old.insert(row, key);
            insert(row, key);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Applies the changes to a second list and returns their number.
    fn check(from: &[u32], to: &[u32]) -> usize {
        let mut keys = from.to_vec();
        let model = RefCell::new(from.to_vec());
        let mut changes = 0;
        let count = RefCell::new(&mut changes);
        sync(
            &mut keys,
            to,
            |row| {
                model.borrow_mut().remove(row);
                **count.borrow_mut() += 1;
            },
            |row, key| {
                model.borrow_mut().insert(row, key);
                **count.borrow_mut() += 1;
            },
        );
        assert_eq!(keys, to);
        assert_eq!(*model.borrow(), to);
        changes
    }

    #[test]
    fn only_differences_are_changed() {
        assert_eq!(check(&[1, 2, 3], &[2, 3, 4]), 2);
        assert_eq!(check(&[5, 6], &[3, 4, 5, 6]), 2);
        assert_eq!(check(&[1, 2, 9], &[1, 4, 9]), 2);
        assert_eq!(check(&[1, 2], &[1, 2]), 0);
        assert_eq!(check(&[], &[7]), 1);
        assert_eq!(check(&[1, 2], &[8, 9]), 4);
        assert_eq!(check(&[1, 2], &[]), 2);
    }
}
