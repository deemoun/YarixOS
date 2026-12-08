//! Start desktop applications by manifest ID. Bundles receive their usual environment
//! and no privileged startup handles. The system directory takes precedence.

use crate::{
    Error, Result,
    bundle::{Bundle, INSTALLED, SYSTEM},
    fs,
    process::Process,
};

/// Resolve a manifest ID. Duplicate IDs within the winning directory are ambiguous.
pub fn resolve(id: &str) -> Result<Bundle> {
    if !crate::bundle::valid_id(id) {
        return Err(Error::INVALID);
    }
    for dir in [SYSTEM, INSTALLED] {
        let items = match fs::read_dir(dir) {
            Err(Error::NOT_FOUND) => continue,
            result => result?,
        };
        let mut found = None;
        for item in items {
            let item = item?;
            if item.is_dir() && item.name.ends_with(".app") {
                let path = fs::path::join(dir, &item.name);
                match Bundle::load(&path) {
                    Ok(bundle) if bundle.id == id => {
                        if found.is_some() {
                            return Err(Error::ALREADY_EXISTS);
                        }
                        found = Some(bundle);
                    }
                    Ok(_) | Err(Error::INVALID | Error::NOT_FOUND | Error::TOO_BIG) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        if let Some(bundle) = found {
            return Ok(bundle);
        }
    }
    Err(Error::NOT_FOUND)
}

/// Start an application by ID.
pub fn app(id: &str) -> Result<Process> {
    resolve(id)?.launch()
}

/// Open a document in a named app. Pass its absolute path as one argument.
pub fn open_with(id: &str, path: &str) -> Result<Process> {
    resolve(id)?
        .command()
        .arg(&crate::env::absolute(path))
        .spawn()
}
