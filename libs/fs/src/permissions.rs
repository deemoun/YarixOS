//! Unix discretionary access decisions for callers with trusted credentials.
//! This policy is independent of mount restrictions and kernel capabilities.
//! The current single-user kernel does not yet supply per-process credentials.

/// Effective IDs used for one access decision.
pub struct Credentials<'a> {
    /// Effective user ID.
    pub uid: u32,
    /// Effective group ID.
    pub gid: u32,
    /// Additional group memberships.
    pub supplementary: &'a [u32],
}

impl Credentials<'_> {
    /// Select exactly one mode class. Requested rights are read (4), write (2)
    /// and execute or directory search (1). Privilege overrides belong in the VFS.
    pub fn allows(&self, owner: u32, group: u32, mode: u16, requested: u16) -> bool {
        let shift = if self.uid == owner {
            6
        } else if self.gid == group || self.supplementary.contains(&group) {
            3
        } else {
            0
        };
        requested & !7 == 0 && ((mode >> shift) & requested) == requested
    }

    /// Check replacement or removal after directory write and search checks.
    pub fn sticky_allows(&self, dir_mode: u16, dir_owner: u32, file_owner: u32) -> bool {
        dir_mode & 0o1000 == 0 || self.uid == dir_owner || self.uid == file_owner
    }
}

/// Apply a process creation mask to the ordinary permission bits.
pub fn creation_mode(requested: u16, umask: u16) -> u16 {
    requested & !umask & 0o777
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn access_classes() {
        let c = Credentials {
            uid: 1000,
            gid: 10,
            supplementary: &[20],
        };
        assert!(!c.allows(1000, 10, 0o077, 4));
        assert!(c.allows(5, 20, 0o750, 5));
        assert!(!c.allows(5, 20, 0o757, 2));
        assert!(c.allows(5, 30, 0o644, 4));
        assert!(!c.allows(5, 30, 0o777, 8));
        assert!(!c.sticky_allows(0o1777, 0, 5));
        assert!(c.sticky_allows(0o1777, 0, 1000));
        assert_eq!(creation_mode(0o666, 0o022), 0o644);
    }
}
