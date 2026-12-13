//! Unix discretionary access decisions for callers with trusted credentials.
//! This policy is independent of mount restrictions and kernel capabilities.
//! The kernel scopes each filesystem operation to its calling process.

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

use crate::{
    BlockDevice, Error, Fs, Ino, Result,
    fs::Class,
    layout::{Inode, k_inode},
};

/// Built-in account groups. Primary groups have the same ID as the account.
pub fn groups(uid: u32) -> &'static [u32] {
    match uid {
        1000 => &[1001],
        _ => &[],
    }
}
/// Decide an access request, including the regular-file execute rule for root.
pub fn allowed(uid: u32, owner: u32, group: u32, mode: u16, dir: bool, rights: u16) -> bool {
    if rights & !7 != 0 {
        return false;
    }
    if uid == 0 {
        return dir || rights & 1 == 0 || mode & 0o111 != 0;
    }
    Credentials {
        uid,
        gid: uid,
        supplementary: groups(uid),
    }
    .allows(owner, group, mode, rights)
}
impl<D: BlockDevice> Fs<D> {
    /// Scope access decisions to the current syscall while the volume is locked.
    /// Host image builders and internal maintenance run without a user identity.
    pub fn as_user<T>(&mut self, uid: u32, f: impl FnOnce(&mut Self) -> T) -> T {
        let old = self.actor.replace(uid);
        let r = f(self);
        self.actor = old;
        r
    }
    pub(crate) fn permit(&self, ino: Ino, i: &Inode, rights: u16) -> Result<()> {
        if self.actor.is_some_and(|uid| {
            if uid == 0 || uid == i.uid {
                !allowed(uid, i.uid, i.gid, i.mode, i.is_dir(), rights)
            } else {
                self.acl_bits(ino, uid, i.gid, i.mode) & rights != rights
            }
        }) {
            return Err(Error::Access);
        }
        Ok(())
    }
    /// Check read (4), write (2), execute or directory search (1).
    pub fn access(&mut self, ino: Ino, rights: u16) -> Result<()> {
        if self.actor.is_none() {
            return Ok(());
        }
        let i = self.inode(ino)?;
        self.permit(ino, &i, rights)
    }
    pub(crate) fn require_owner(&self, i: &Inode) -> Result<()> {
        if self.actor.is_some_and(|u| u != 0 && u != i.uid) {
            return Err(Error::Access);
        }
        Ok(())
    }
    pub(crate) fn require_link_owner(&mut self, ino: Ino) -> Result<()> {
        let i = self.inode(ino)?;
        self.require_owner(&i)
    }
    pub(crate) fn volume_admin(&self) -> Result<()> {
        if matches!(self.actor, None | Some(0 | 1000)) {
            Ok(())
        } else {
            Err(Error::Access)
        }
    }
    pub(crate) fn may_remove(&mut self, parent: &Inode, child: Ino) -> Result<()> {
        if let Some(uid) = self.actor
            && uid != 0
            && parent.mode & 0o1000 != 0
            && uid != parent.uid
            && uid != self.inode(child)?.uid
        {
            return Err(Error::Access);
        }
        Ok(())
    }
    /// Atomic owner/group change. Only root may change owner. Owners may select a group they belong to.
    pub fn chown(&mut self, ino: Ino, owner: Option<u32>, group: Option<u32>) -> Result<()> {
        self.writable()?;
        let mut i = self.inode(ino)?;
        self.require_owner(&i)?;
        if let Some(uid) = self.actor
            && uid != 0
            && (owner.is_some_and(|u| u != uid) || group.is_some_and(|g| g != uid && !self.member(uid, g)))
        {
            return Err(Error::Access);
        }
        i.uid = owner.unwrap_or(i.uid);
        i.gid = group.unwrap_or(i.gid);
        i.mode &= !0o6000;
        self.ensure_space(self.meta_bound(2, 1), Class::Normal)?;
        self.op(|fs| {
            fs.owners = true;
            fs.tree_put(k_inode(ino), &i.encode())
        })
    }
}
