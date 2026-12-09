//! What a relay or a machine says it can do, in major 1: a relay in its
//! `Challenge`, a machine in its `Prove`. Each end uses new behaviour only
//! where the other lists it, so an addition needs no version. The names are
//! the registry's (`capabilities.toml`, whose constants are
//! [`crate::capability`]). Legacy has none: a connection in legacy lists
//! nothing.

/// The most names one end lists: so either list fits a frame.
pub const MOST: usize = 16;

/// The most bytes of one name, in UTF-8.
pub const LONGEST: usize = 32;

/// The capabilities one end listed. What was read may break the bounds:
/// a relay refuses such a proof, and a machine ends the connection on such
/// a challenge ([`Capabilities::within_bounds`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities(Vec<String>);

impl Capabilities {
    /// `names`, as an end lists them; `None` past [`MOST`] names or a name
    /// past [`LONGEST`] bytes.
    pub fn new(names: impl IntoIterator<Item = impl Into<String>>) -> Option<Capabilities> {
        let listed = Capabilities(names.into_iter().map(Into::into).collect());
        listed.within_bounds().then_some(listed)
    }

    /// What the other end listed, as it came.
    pub(crate) fn read(names: Vec<String>) -> Capabilities {
        Capabilities(names)
    }

    /// Whether at most [`MOST`] names are listed, each at most [`LONGEST`]
    /// bytes.
    pub fn within_bounds(&self) -> bool {
        self.0.len() <= MOST && self.0.iter().all(|name| name.len() <= LONGEST)
    }

    /// Whether `name` is listed.
    pub fn lists(&self, name: &str) -> bool {
        self.0.iter().any(|listed| listed == name)
    }

    /// The names, in the order listed.
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_within_its_bounds_is_made_and_one_past_them_isnt() {
        let most = Capabilities::new((0..MOST).map(|i| format!("{i:0>width$}", width = LONGEST))).unwrap();
        assert!(most.within_bounds() && most.lists(&"0".repeat(LONGEST)));
        assert_eq!(Capabilities::new((0..=MOST).map(|i| i.to_string())), None);
        assert_eq!(Capabilities::new(["a".repeat(LONGEST + 1)]), None);
        assert!(!Capabilities::read(vec!["é".repeat(LONGEST / 2 + 1)]).within_bounds(), "bytes, not characters");
    }
}
