//! Filename ordering that matches what the user sees in Explorer and
//! Finder: runs of digits compare as numbers, everything else ignores
//! case. A plain string sort puts `shot10` before `shot2`, which is the
//! wrong order for a tool whose whole output is "these files, in order".

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => break,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (n, m) = (take_number(&mut x), take_number(&mut y));
                // Without leading zeros a longer run is a bigger number,
                // so this never has to parse and can't overflow.
                let ord = n.len().cmp(&m.len()).then_with(|| n.cmp(&m));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(c), Some(d)) => {
                let ord = c.to_lowercase().cmp(d.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                x.next();
                y.next();
            }
        }
    }
    // `a1` and `a01`, or names differing only by case: any stable order.
    a.cmp(b)
}

fn take_number(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut out = String::new();
    while let Some(c) = it.next_if(|c| c.is_ascii_digit()) {
        out.push(c);
    }
    out.trim_start_matches('0').to_string()
}

/// Sort paths by filename in natural order.
pub fn sort_paths(paths: &mut [PathBuf]) {
    fn name(p: &Path) -> std::borrow::Cow<'_, str> {
        p.file_name().unwrap_or_default().to_string_lossy()
    }
    paths.sort_by(|a, b| natural_cmp(&name(a), &name(b)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_the_way_explorer_shows_files() {
        let mut v: Vec<PathBuf> = ["shot10.mp4", "Shot2.mp4", "shot1.mp4", "shot02b.mp4", "intro.mp4"]
            .iter()
            .map(PathBuf::from)
            .collect();
        sort_paths(&mut v);
        let names: Vec<_> = v.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(names, ["intro.mp4", "shot1.mp4", "Shot2.mp4", "shot02b.mp4", "shot10.mp4"]);
    }

    #[test]
    fn long_digit_runs_and_equal_numbers_are_ordered() {
        assert_eq!(natural_cmp("a99999999999999999999999", "a100000000000000000000000"), Ordering::Less);
        assert_ne!(natural_cmp("a01", "a1"), Ordering::Equal);
        assert_eq!(natural_cmp("a01x", "a1y"), Ordering::Less);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
    }
}
