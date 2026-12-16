//! A list cut into runs of a given length.

/// The items in runs of `chunk_size` (the last one shorter). A size of 0 or less: no chunks.
pub fn chunk<T: Clone>(items: &[T], chunk_size: i64) -> Vec<Vec<T>> {
    if chunk_size <= 0 {
        return Vec::new();
    }
    items.chunks(chunk_size as usize).map(<[T]>::to_vec).collect()
}

#[cfg(test)]
mod tests {
    use super::chunk;

    #[test]
    fn chunks_as_recorded() {
        assert_eq!(chunk(&[1, 2, 3, 4, 5], 2), vec![vec![1, 2], vec![3, 4], vec![5]]);
        assert_eq!(chunk(&[1, 2, 3], 1), vec![vec![1], vec![2], vec![3]]);
        assert_eq!(chunk(&[1, 2, 3], 3), vec![vec![1, 2, 3]]);
        assert_eq!(chunk(&[1, 2, 3], 10), vec![vec![1, 2, 3]]);
        assert_eq!(chunk(&[1, 2, 3], 0), Vec::<Vec<i32>>::new());
        assert_eq!(chunk(&[1, 2, 3], -1), Vec::<Vec<i32>>::new());
        assert_eq!(chunk(&[] as &[i32], 2), Vec::<Vec<i32>>::new());
    }
}
