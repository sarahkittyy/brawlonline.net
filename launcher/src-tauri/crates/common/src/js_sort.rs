//! `Array.prototype.sort(comparefn)` as V8 does it, for any length: V8's TimSort
//! (third_party/v8/builtins/array-sort.tq, the same since V8 7.0 and in Electron 34's V8 13.2), with
//! its comparator calls in its order. With a comparator that orders consistently every stable sort
//! gives the same result; this one is for a comparator that does not (a difference that is NaN for
//! some items, which V8 takes as 0), where the result is whatever V8's runs, gallops and merges
//! make of it. (`js::sort_by_number` is the same sort for fewer than 64 items.)
//!
//! The comparator answers a number, as `comparefn`'s result after ToNumber; NaN counts as 0.

/// Sorts `items` as `items.sort((a, b) => compare(a, b))` does in V8. `compare` is called exactly
/// as often and on the same pairs, in the same order, as V8 calls `comparefn`.
pub fn array_sort<T>(items: &mut Vec<T>, mut compare: impl FnMut(&T, &T) -> f64) {
    let n = items.len();
    if n < 2 {
        return;
    }
    let order = {
        let items: &Vec<T> = items;
        let mut state = SortState {
            compare: |a: usize, b: usize| {
                let v = compare(&items[a], &items[b]);
                if v.is_nan() {
                    0.0
                } else {
                    v
                }
            },
            work: (0..n).collect(),
            min_gallop: MIN_GALLOP_WINS,
            runs: Vec::new(),
        };
        state.sort();
        state.work
    };
    let mut slots: Vec<Option<T>> = std::mem::take(items).into_iter().map(Some).collect();
    items.extend(order.into_iter().map(|i| slots[i].take().expect("each item once")));
}

const MIN_GALLOP_WINS: isize = 7;

struct SortState<C: FnMut(usize, usize) -> f64> {
    compare: C,
    /// The work array: indexes of the items.
    work: Vec<usize>,
    min_gallop: isize,
    /// Pending runs: (base, length).
    runs: Vec<(isize, isize)>,
}

impl<C: FnMut(usize, usize) -> f64> SortState<C> {
    fn cmp(&mut self, a: usize, b: usize) -> f64 {
        (self.compare)(a, b)
    }

    fn w(&self, i: isize) -> usize {
        self.work[i as usize]
    }

    /// ArrayTimSortImpl.
    fn sort(&mut self) {
        let length = self.work.len() as isize;
        let mut remaining = length;
        let mut low = 0;
        let min_run_length = compute_min_run_length(remaining);
        while remaining != 0 {
            let mut current_run_length = self.count_and_make_run(low, low + remaining);
            if current_run_length < min_run_length {
                let forced = min_run_length.min(remaining);
                self.binary_insertion_sort(low, low + current_run_length, low + forced);
                current_run_length = forced;
            }
            self.runs.push((low, current_run_length));
            self.merge_collapse();
            low += current_run_length;
            remaining -= current_run_length;
        }
        self.merge_force_collapse();
    }

    /// CountAndMakeRun: the run at `low_arg`, reversed when it strictly descends.
    fn count_and_make_run(&mut self, low_arg: isize, high: isize) -> isize {
        let low = low_arg + 1;
        if low == high {
            return 1;
        }
        let mut run_length = 2;
        let element_low = self.w(low);
        let element_low_pre = self.w(low - 1);
        let order = self.cmp(element_low, element_low_pre);
        let is_descending = order < 0.0;
        let mut previous = element_low;
        let mut idx = low + 1;
        while idx < high {
            let current = self.w(idx);
            let order = self.cmp(current, previous);
            if is_descending {
                if order >= 0.0 {
                    break;
                }
            } else if order < 0.0 {
                break;
            }
            previous = current;
            run_length += 1;
            idx += 1;
        }
        if is_descending {
            self.work[low_arg as usize..(low_arg + run_length) as usize].reverse();
        }
        run_length
    }

    /// BinaryInsertionSort of [low, high), [low, start_arg) being sorted already.
    fn binary_insertion_sort(&mut self, low: isize, start_arg: isize, high: isize) {
        let mut start = if low == start_arg { start_arg + 1 } else { start_arg };
        while start < high {
            let mut left = low;
            let mut right = start;
            let pivot = self.w(start);
            while left < right {
                let mid = left + ((right - left) >> 1);
                let order = self.cmp(pivot, self.w(mid));
                if order < 0.0 {
                    right = mid;
                } else {
                    left = mid + 1;
                }
            }
            let mut p = start;
            while p > left {
                self.work[p as usize] = self.work[(p - 1) as usize];
                p -= 1;
            }
            self.work[left as usize] = pivot;
            start += 1;
        }
    }

    fn run_length(&self, i: isize) -> isize {
        self.runs[i as usize].1
    }

    /// RunInvariantEstablished.
    fn run_invariant_established(&self, n: isize) -> bool {
        if n < 2 {
            return true;
        }
        self.run_length(n - 2) > self.run_length(n - 1) + self.run_length(n)
    }

    /// MergeCollapse.
    fn merge_collapse(&mut self) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() as isize - 2;
            if !self.run_invariant_established(n + 1) || !self.run_invariant_established(n) {
                if self.run_length(n - 1) < self.run_length(n + 1) {
                    n -= 1;
                }
                self.merge_at(n);
            } else if self.run_length(n) <= self.run_length(n + 1) {
                self.merge_at(n);
            } else {
                break;
            }
        }
    }

    /// MergeForceCollapse.
    fn merge_force_collapse(&mut self) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() as isize - 2;
            if n > 0 && self.run_length(n - 1) < self.run_length(n + 1) {
                n -= 1;
            }
            self.merge_at(n);
        }
    }

    /// MergeAt: merges runs i and i + 1.
    fn merge_at(&mut self, i: isize) {
        let stack_size = self.runs.len() as isize;
        let (mut base_a, mut length_a) = self.runs[i as usize];
        let (base_b, mut length_b) = self.runs[(i + 1) as usize];
        self.runs[i as usize].1 = length_a + length_b;
        if i == stack_size - 3 {
            self.runs[(i + 1) as usize] = self.runs[(i + 2) as usize];
        }
        self.runs.pop();

        // Where does b start in a? Elements in a before that can be ignored.
        let key_right = self.w(base_b);
        let k = self.gallop_right(Arr::Work, key_right, base_a, length_a, 0);
        base_a += k;
        length_a -= k;
        if length_a == 0 {
            return;
        }
        // Where does a end in b? Elements in b after that can be ignored.
        let key_left = self.w(base_a + length_a - 1);
        length_b = self.gallop_left(Arr::Work, key_left, base_b, length_b, length_b - 1);
        if length_b == 0 {
            return;
        }
        if length_a <= length_b {
            self.merge_low(base_a, length_a, base_b, length_b, &mut Vec::new());
        } else {
            self.merge_high(base_a, length_a, base_b, length_b, &mut Vec::new());
        }
    }

    fn at(&self, arr: Arr, temp: &[usize], i: isize) -> usize {
        match arr {
            Arr::Work => self.w(i),
            Arr::Temp => temp[i as usize],
        }
    }

    /// GallopLeft over the work array.
    fn gallop_left(&mut self, arr: Arr, key: usize, base: isize, length: isize, hint: isize) -> isize {
        self.gallop_left_in(arr, &[], key, base, length, hint)
    }

    /// GallopLeft: where `key` goes in the sorted [base, base + length), left of equal ones.
    fn gallop_left_in(&mut self, arr: Arr, temp: &[usize], key: usize, base: isize, length: isize, hint: isize) -> isize {
        let mut last_ofs: isize = 0;
        let mut offset: isize = 1;
        let base_hint_element = self.at(arr, temp, base + hint);
        let order = self.cmp(base_hint_element, key);
        if order < 0.0 {
            // a[hint] < key: gallop right, until a[hint + lastOfs] < key <= a[hint + offset].
            let max_ofs = length - hint;
            while offset < max_ofs {
                let offset_element = self.at(arr, temp, base + hint + offset);
                let order = self.cmp(offset_element, key);
                // a[hint + offset] >= key? Break.
                if order >= 0.0 {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
                if offset <= 0 {
                    offset = max_ofs;
                }
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            last_ofs += hint;
            offset += hint;
        } else {
            // key <= a[hint]: gallop left, until a[hint - offset] < key <= a[hint - lastOfs].
            let max_ofs = hint + 1;
            while offset < max_ofs {
                let offset_element = self.at(arr, temp, base + hint - offset);
                let order = self.cmp(offset_element, key);
                if order < 0.0 {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
                if offset <= 0 {
                    offset = max_ofs;
                }
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            let tmp = last_ofs;
            last_ofs = hint - offset;
            offset = hint - tmp;
        }
        // a[lastOfs] < key <= a[offset]: a binary search, with a[lastOfs - 1] < key <= a[offset].
        last_ofs += 1;
        while last_ofs < offset {
            let m = last_ofs + ((offset - last_ofs) >> 1);
            let order = self.cmp(self.at(arr, temp, base + m), key);
            if order < 0.0 {
                last_ofs = m + 1; // a[m] < key.
            } else {
                offset = m; // key <= a[m].
            }
        }
        offset
    }

    /// GallopRight over the work array.
    fn gallop_right(&mut self, arr: Arr, key: usize, base: isize, length: isize, hint: isize) -> isize {
        self.gallop_right_in(arr, &[], key, base, length, hint)
    }

    /// GallopRight: where `key` goes in the sorted [base, base + length), right of equal ones.
    fn gallop_right_in(&mut self, arr: Arr, temp: &[usize], key: usize, base: isize, length: isize, hint: isize) -> isize {
        let mut last_ofs: isize = 0;
        let mut offset: isize = 1;
        let base_hint_element = self.at(arr, temp, base + hint);
        let order = self.cmp(key, base_hint_element);
        if order < 0.0 {
            // key < a[hint]: gallop left, until a[hint - offset] <= key < a[hint - lastOfs].
            let max_ofs = hint + 1;
            while offset < max_ofs {
                let offset_element = self.at(arr, temp, base + hint - offset);
                let order = self.cmp(key, offset_element);
                if order >= 0.0 {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
                if offset <= 0 {
                    offset = max_ofs;
                }
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            let tmp = last_ofs;
            last_ofs = hint - offset;
            offset = hint - tmp;
        } else {
            // a[hint] <= key: gallop right, until a[hint + lastOfs] <= key < a[hint + offset].
            let max_ofs = length - hint;
            while offset < max_ofs {
                let offset_element = self.at(arr, temp, base + hint + offset);
                let order = self.cmp(key, offset_element);
                // a[hint + offset] <= key.
                if order < 0.0 {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
                if offset <= 0 {
                    offset = max_ofs;
                }
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            last_ofs += hint;
            offset += hint;
        }
        last_ofs += 1;
        while last_ofs < offset {
            let m = last_ofs + ((offset - last_ofs) >> 1);
            let order = self.cmp(key, self.at(arr, temp, base + m));
            if order < 0.0 {
                offset = m; // key < a[m].
            } else {
                last_ofs = m + 1; // a[m] <= key.
            }
        }
        offset
    }

    fn copy_work(&mut self, from: isize, to: isize, count: isize) {
        // (Copy() of array-sort.tq: an overlapping copy within the work array goes the safe way.)
        let (from, to, count) = (from as usize, to as usize, count as usize);
        self.work.copy_within(from..from + count, to);
    }

    /// MergeLow: merges [base_a, +length_a) and [base_b, +length_b), a's being the shorter run
    /// (copied into a temporary array), from the front.
    fn merge_low(&mut self, base_a: isize, length_a_arg: isize, base_b: isize, length_b_arg: isize, temp: &mut Vec<usize>) {
        let mut length_a = length_a_arg;
        let mut length_b = length_b_arg;
        temp.clear();
        temp.extend_from_slice(&self.work[base_a as usize..(base_a + length_a) as usize]);
        let mut dest = base_a;
        let mut cursor_temp: isize = 0;
        let mut cursor_b = base_b;

        self.work[dest as usize] = self.w(cursor_b);
        dest += 1;
        cursor_b += 1;

        enum End {
            Succeed,
            CopyB,
        }
        let end = 'merge: {
            length_b -= 1;
            if length_b == 0 {
                break 'merge End::Succeed;
            }
            if length_a == 1 {
                break 'merge End::CopyB;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let mut nof_wins_a: isize = 0;
                let mut nof_wins_b: isize = 0;
                // Straightforward merge until one run appears to win consistently.
                loop {
                    let order = self.cmp(self.w(cursor_b), temp[cursor_temp as usize]);
                    if order < 0.0 {
                        self.work[dest as usize] = self.w(cursor_b);
                        dest += 1;
                        cursor_b += 1;
                        nof_wins_b += 1;
                        length_b -= 1;
                        nof_wins_a = 0;
                        if length_b == 0 {
                            break 'merge End::Succeed;
                        }
                        if nof_wins_b >= min_gallop {
                            break;
                        }
                    } else {
                        self.work[dest as usize] = temp[cursor_temp as usize];
                        dest += 1;
                        cursor_temp += 1;
                        nof_wins_a += 1;
                        length_a -= 1;
                        nof_wins_b = 0;
                        if length_a == 1 {
                            break 'merge End::CopyB;
                        }
                        if nof_wins_a >= min_gallop {
                            break;
                        }
                    }
                }
                // One run is winning so consistently that galloping may be a huge win.
                min_gallop += 1;
                let mut first_iteration = true;
                while nof_wins_a >= MIN_GALLOP_WINS || nof_wins_b >= MIN_GALLOP_WINS || first_iteration {
                    first_iteration = false;
                    min_gallop = (min_gallop - 1).max(1);
                    self.min_gallop = min_gallop;

                    let key = self.w(cursor_b);
                    nof_wins_a = self.gallop_right_in(Arr::Temp, temp, key, cursor_temp, length_a, 0);
                    if nof_wins_a > 0 {
                        let (from, count) = (cursor_temp as usize, nof_wins_a as usize);
                        self.work[dest as usize..dest as usize + count].copy_from_slice(&temp[from..from + count]);
                        dest += nof_wins_a;
                        cursor_temp += nof_wins_a;
                        length_a -= nof_wins_a;
                        if length_a == 1 {
                            break 'merge End::CopyB;
                        }
                        // lengthA == 0 is impossible now if the comparison function is consistent,
                        // but we can't assume that it is.
                        if length_a == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    self.work[dest as usize] = self.w(cursor_b);
                    dest += 1;
                    cursor_b += 1;
                    length_b -= 1;
                    if length_b == 0 {
                        break 'merge End::Succeed;
                    }

                    let key = temp[cursor_temp as usize];
                    nof_wins_b = self.gallop_left(Arr::Work, key, cursor_b, length_b, 0);
                    if nof_wins_b > 0 {
                        self.copy_work(cursor_b, dest, nof_wins_b);
                        dest += nof_wins_b;
                        cursor_b += nof_wins_b;
                        length_b -= nof_wins_b;
                        if length_b == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    self.work[dest as usize] = temp[cursor_temp as usize];
                    dest += 1;
                    cursor_temp += 1;
                    length_a -= 1;
                    if length_a == 1 {
                        break 'merge End::CopyB;
                    }
                }
                min_gallop += 1; // Penalize it for leaving galloping mode.
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::Succeed => {
                if length_a > 0 {
                    let (from, count) = (cursor_temp as usize, length_a as usize);
                    self.work[dest as usize..dest as usize + count].copy_from_slice(&temp[from..from + count]);
                }
            }
            End::CopyB => {
                // The last element of run A belongs at the end of the merge.
                self.copy_work(cursor_b, dest, length_b);
                self.work[(dest + length_b) as usize] = temp[cursor_temp as usize];
            }
        }
    }

    /// MergeHigh: as MergeLow, b's being the shorter run, from the back.
    fn merge_high(&mut self, base_a: isize, length_a_arg: isize, base_b: isize, length_b_arg: isize, temp: &mut Vec<usize>) {
        let mut length_a = length_a_arg;
        let mut length_b = length_b_arg;
        temp.clear();
        temp.extend_from_slice(&self.work[base_b as usize..(base_b + length_b) as usize]);
        let mut dest = base_b + length_b - 1;
        let mut cursor_temp = length_b - 1;
        let mut cursor_a = base_a + length_a - 1;

        self.work[dest as usize] = self.w(cursor_a);
        dest -= 1;
        cursor_a -= 1;

        enum End {
            Succeed,
            CopyA,
        }
        let end = 'merge: {
            length_a -= 1;
            if length_a == 0 {
                break 'merge End::Succeed;
            }
            if length_b == 1 {
                break 'merge End::CopyA;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let mut nof_wins_a: isize = 0;
                let mut nof_wins_b: isize = 0;
                loop {
                    let order = self.cmp(temp[cursor_temp as usize], self.w(cursor_a));
                    if order < 0.0 {
                        self.work[dest as usize] = self.w(cursor_a);
                        dest -= 1;
                        cursor_a -= 1;
                        nof_wins_a += 1;
                        length_a -= 1;
                        nof_wins_b = 0;
                        if length_a == 0 {
                            break 'merge End::Succeed;
                        }
                        if nof_wins_a >= min_gallop {
                            break;
                        }
                    } else {
                        self.work[dest as usize] = temp[cursor_temp as usize];
                        dest -= 1;
                        cursor_temp -= 1;
                        nof_wins_b += 1;
                        length_b -= 1;
                        nof_wins_a = 0;
                        if length_b == 1 {
                            break 'merge End::CopyA;
                        }
                        if nof_wins_b >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                let mut first_iteration = true;
                while nof_wins_a >= MIN_GALLOP_WINS || nof_wins_b >= MIN_GALLOP_WINS || first_iteration {
                    first_iteration = false;
                    min_gallop = (min_gallop - 1).max(1);
                    self.min_gallop = min_gallop;

                    let key = temp[cursor_temp as usize];
                    let k = self.gallop_right(Arr::Work, key, base_a, length_a, length_a - 1);
                    nof_wins_a = length_a - k;
                    if nof_wins_a > 0 {
                        dest -= nof_wins_a;
                        cursor_a -= nof_wins_a;
                        self.copy_work(cursor_a + 1, dest + 1, nof_wins_a);
                        length_a -= nof_wins_a;
                        if length_a == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    self.work[dest as usize] = temp[cursor_temp as usize];
                    dest -= 1;
                    cursor_temp -= 1;
                    length_b -= 1;
                    if length_b == 1 {
                        break 'merge End::CopyA;
                    }

                    let key = self.w(cursor_a);
                    let k = self.gallop_left_in(Arr::Temp, temp, key, 0, length_b, length_b - 1);
                    nof_wins_b = length_b - k;
                    if nof_wins_b > 0 {
                        dest -= nof_wins_b;
                        cursor_temp -= nof_wins_b;
                        let (from, count) = ((cursor_temp + 1) as usize, nof_wins_b as usize);
                        self.work[(dest + 1) as usize..(dest + 1) as usize + count].copy_from_slice(&temp[from..from + count]);
                        length_b -= nof_wins_b;
                        if length_b == 1 {
                            break 'merge End::CopyA;
                        }
                        // lengthB == 0 is impossible now if the comparison function is consistent,
                        // but we can't assume that it is.
                        if length_b == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    self.work[dest as usize] = self.w(cursor_a);
                    dest -= 1;
                    cursor_a -= 1;
                    length_a -= 1;
                    if length_a == 0 {
                        break 'merge End::Succeed;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::Succeed => {
                if length_b > 0 {
                    let start = (dest - (length_b - 1)) as usize;
                    self.work[start..start + length_b as usize].copy_from_slice(&temp[..length_b as usize]);
                }
            }
            End::CopyA => {
                // The first element of run B belongs at the front of the merge.
                dest -= length_a;
                cursor_a -= length_a;
                self.copy_work(cursor_a + 1, dest + 1, length_a);
                self.work[dest as usize] = temp[cursor_temp as usize];
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Arr {
    Work,
    Temp,
}

/// ComputeMinRunLength.
fn compute_min_run_length(n_arg: isize) -> isize {
    let mut n = n_arg;
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

#[cfg(test)]
mod tests {
    use super::array_sort;

    #[test]
    fn sorts_numbers_and_keeps_equal_ones_in_order() {
        let mut items: Vec<(i32, usize)> = (0..1000).map(|i| (((i * 7919) % 101) as i32, i)).collect();
        let mut expected = items.clone();
        expected.sort_by_key(|x| x.0);
        array_sort(&mut items, |a, b| f64::from(a.0 - b.0));
        assert_eq!(items, expected);
    }
}
