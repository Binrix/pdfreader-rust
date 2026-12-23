//! Keeps a list of elements in step with a changing choice of rows.

use slint::{Model, VecModel};

/// A single step from one list to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change<K> {
    /// The row at this position goes away.
    Remove(usize),
    /// A row with this key appears at this position.
    Insert(usize, K),
}

/// Changes `old` into `new` by removing and inserting single keys.
///
/// Both lists are ascending. `apply` is told each change at the time it
/// happens, so that models can follow. Rows that stay are not touched: Slint
/// keeps their elements, with images and text that are already on the GPU.
pub fn sync<K: Ord + Copy>(old: &mut Vec<K>, new: &[K], mut apply: impl FnMut(Change<K>)) {
    for row in (0..old.len()).rev() {
        if new.binary_search(&old[row]).is_err() {
            old.remove(row);
            apply(Change::Remove(row));
        }
    }
    for (row, &key) in new.iter().enumerate() {
        if old.get(row) != Some(&key) {
            old.insert(row, key);
            apply(Change::Insert(row, key));
        }
    }
}

/// Sets a row only if it differs, because every set redraws the element.
pub fn update<T: PartialEq + Clone + 'static>(model: &VecModel<T>, row: usize, value: T) {
    if model.row_data(row).as_ref() != Some(&value) {
        model.set_row_data(row, value);
    }
}

/// Gives a model new contents and touches only the rows that differ.
pub fn replace<T: PartialEq + Clone + 'static>(model: &VecModel<T>, new: &[T]) {
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
    let old = model.row_count();
    for (row, value) in new[..old].iter().enumerate() {
        update(model, row, value.clone());
    }
    if new.len() > old {
        model.extend_from_slice(&new[old..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies the changes to a second list and returns their number.
    fn check<K: Ord + Copy + std::fmt::Debug>(from: &[K], to: &[K]) -> usize {
        let mut keys = from.to_vec();
        let mut model = from.to_vec();
        let mut changes = 0;
        sync(&mut keys, to, |change| {
            changes += 1;
            match change {
                Change::Remove(row) => {
                    model.remove(row);
                }
                Change::Insert(row, key) => model.insert(row, key),
            }
        });
        assert_eq!(keys, to);
        assert_eq!(model, to);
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

    #[test]
    fn a_key_that_differs_in_one_part_is_replaced() {
        let from = [(1, None), (2, Some(5)), (3, None)];
        let to = [(1, None), (2, None), (3, Some(1))];
        assert_eq!(check(&from, &to), 4);
    }

    #[test]
    fn a_model_takes_on_any_contents() {
        let model = VecModel::from(vec![1, 2, 3]);
        for new in [&[1, 5][..], &[1, 5, 6, 7], &[], &[8]] {
            replace(&model, new);
            assert_eq!(model.iter().collect::<Vec<_>>(), new);
        }
    }

    #[test]
    fn changes_are_told_one_after_another() {
        let mut told = Vec::new();
        sync(&mut vec![1, 2, 5], &[2, 3, 4], |change| told.push(change));
        let expected = [
            Change::Remove(2),
            Change::Remove(0),
            Change::Insert(1, 3),
            Change::Insert(2, 4),
        ];
        assert_eq!(told, expected);
    }
}
