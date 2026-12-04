//! What a power cut can leave of a file: what was flushed, with the rest cut off or zeroed.

use crash_test::power_cut;

const FILE: [u8; 6] = [1, 2, 3, 4, 5, 6];

#[test]
fn what_came_after_the_flush_is_cut_off_or_zeroed() {
    assert_eq!(
        power_cut(&FILE, 4),
        [vec![1, 2, 3, 4], vec![1, 2, 3, 4, 0, 0]]
    );
}

#[test]
fn a_file_never_flushed_leaves_nothing_or_zeros() {
    assert_eq!(power_cut(&FILE, 0), [vec![], vec![0; 6]]);
}

#[test]
fn a_file_flushed_whole_is_left_whole() {
    assert_eq!(power_cut(&FILE, 6), [FILE.to_vec(), FILE.to_vec()]);
    // A file that was shortened after its flush cannot be longer than it is.
    assert_eq!(power_cut(&FILE, 7), [FILE.to_vec(), FILE.to_vec()]);
}
