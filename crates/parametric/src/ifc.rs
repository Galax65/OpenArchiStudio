//! What `ifc` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

pub mod classes;

/// The digits of an IFC GlobalId, in order.
pub const DIGITS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";

/// The 128 bits an IFC GlobalId holds; none for one that isn't 22 of its digits, the first at most 3.
pub fn expand(text: &str) -> Option<u128> {
    let b = text.as_bytes();
    if b.len() != 22 {
        return None;
    }
    b.iter()
        .try_fold(0u128, |v, c| {
            let d = DIGITS.iter().position(|x| x == c)? as u128;
            (v >> 122 == 0).then_some((v << 6) | d)
        })
        .filter(|_| DIGITS.iter().position(|x| *x == b[0]).is_some_and(|d| d < 4))
}
