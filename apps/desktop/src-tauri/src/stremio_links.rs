//! Makes this the app that opens `stremio://` links, and gives them back.
//!
//! Only the user's own part of the registry is touched. The command that was there before is
//! kept next to ours until it is put back.

use std::io;

const SCHEME: &str = "stremio";
const COMMAND: &str = r"stremio\shell\open\command";
/// The unnamed value of a key.
const MAIN: &str = "";
/// What we wrote. If the command is another now, a different app took over.
const OURS: &str = "StreamingappCommand";
const BEFORE: &str = "StreamingappBefore";

/// Where Windows keeps which app opens what. Paths are below `Software\Classes`.
pub trait Keys {
    fn get(&self, path: &str, name: &str) -> Option<String>;
    fn set(&self, path: &str, name: &str, value: &str) -> io::Result<()>;
    /// Does nothing when it is missing.
    fn remove(&self, path: &str, name: &str) -> io::Result<()>;
    /// With everything below it.
    fn remove_key(&self, path: &str) -> io::Result<()>;
}

/// To be called at every start, because the app may have moved.
pub fn register(keys: &dyn Keys, exe: &str) -> io::Result<()> {
    let command = format!("\"{exe}\" \"%1\"");
    let now = keys.get(COMMAND, MAIN);
    if now.is_none() || now != keys.get(COMMAND, OURS) {
        match &now {
            Some(other) => keys.set(COMMAND, BEFORE, other)?,
            None => {
                keys.remove(COMMAND, BEFORE)?;
                keys.set(SCHEME, MAIN, "URL:stremio")?;
                keys.set(SCHEME, "URL Protocol", "")?;
            }
        }
    }
    // First, so that an interrupted change is still recognised as ours.
    keys.set(COMMAND, OURS, &command)?;
    keys.set(COMMAND, MAIN, &command)
}

pub fn unregister(keys: &dyn Keys) -> io::Result<()> {
    let ours = keys.get(COMMAND, OURS);
    if ours.is_none() {
        return Ok(());
    }
    let before = keys.get(COMMAND, BEFORE);
    if keys.get(COMMAND, MAIN) == ours {
        match &before {
            Some(other) => keys.set(COMMAND, MAIN, other)?,
            None => return keys.remove_key(SCHEME),
        }
    }
    keys.remove(COMMAND, BEFORE)?;
    keys.remove(COMMAND, OURS)
}

#[cfg(windows)]
pub mod windows {
    use std::{env, io};

    use media_app::{LinkError, LinkRegistration};
    use windows_registry::{CURRENT_USER, Key};

    use super::{Keys, register, unregister};

    /// Asks Windows to open the links with this app.
    pub struct Registration;

    impl LinkRegistration for Registration {
        fn set(&self, on: bool) -> Result<(), LinkError> {
            let change = || {
                let classes = Classes(CURRENT_USER.create(r"Software\Classes")?);
                if !on {
                    return unregister(&classes);
                }
                let exe = env::current_exe()?;
                let exe = exe.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
                register(&classes, exe)
            };
            change().map_err(|_| LinkError)
        }
    }

    struct Classes(Key);

    impl Keys for Classes {
        fn get(&self, path: &str, name: &str) -> Option<String> {
            self.0.open(path).ok()?.get_string(name).ok()
        }

        fn set(&self, path: &str, name: &str, value: &str) -> io::Result<()> {
            Ok(self.0.create(path)?.set_string(name, value)?)
        }

        fn remove(&self, path: &str, name: &str) -> io::Result<()> {
            if self.get(path, name).is_some() {
                // Opening is not enough to change something.
                self.0.create(path)?.remove_value(name)?;
            }
            Ok(())
        }

        fn remove_key(&self, path: &str) -> io::Result<()> {
            Ok(self.0.remove_tree(path)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::BTreeMap};

    use super::*;

    #[derive(Default)]
    struct Fake(RefCell<BTreeMap<(String, String), String>>);

    impl Keys for Fake {
        fn get(&self, path: &str, name: &str) -> Option<String> {
            self.0.borrow().get(&(path.into(), name.into())).cloned()
        }
        fn set(&self, path: &str, name: &str, value: &str) -> io::Result<()> {
            let key = (path.to_owned(), name.to_owned());
            self.0.borrow_mut().insert(key, value.into());
            Ok(())
        }
        fn remove(&self, path: &str, name: &str) -> io::Result<()> {
            self.0.borrow_mut().remove(&(path.into(), name.into()));
            Ok(())
        }
        fn remove_key(&self, path: &str) -> io::Result<()> {
            let below = format!("{path}\\");
            let mut values = self.0.borrow_mut();
            values.retain(|(at, _), _| at != path && !at.starts_with(&below));
            Ok(())
        }
    }

    const OTHER: &str = r#""C:\Other\other.exe" "%1""#;

    fn with_another_app() -> Fake {
        let keys = Fake::default();
        keys.set(SCHEME, MAIN, "URL:Other").unwrap();
        keys.set(SCHEME, "URL Protocol", "").unwrap();
        keys.set(COMMAND, MAIN, OTHER).unwrap();
        keys
    }

    #[test]
    fn turning_it_off_gives_the_links_back() {
        for keys in [with_another_app(), Fake::default()] {
            let before = keys.0.borrow().clone();
            register(&keys, r"C:\Program Files\App\app.exe").unwrap();
            assert_eq!(
                keys.get(COMMAND, MAIN).unwrap(),
                r#""C:\Program Files\App\app.exe" "%1""#
            );
            assert!(keys.get(SCHEME, "URL Protocol").is_some());
            unregister(&keys).unwrap();
            assert_eq!(*keys.0.borrow(), before);
            // A second time has nothing left to do.
            unregister(&keys).unwrap();
            assert_eq!(*keys.0.borrow(), before);
        }
    }

    #[test]
    fn another_app_that_took_over_is_left_alone() {
        for keys in [with_another_app(), Fake::default()] {
            register(&keys, "app.exe").unwrap();
            keys.set(COMMAND, MAIN, "newer.exe").unwrap();
            unregister(&keys).unwrap();
            assert_eq!(keys.get(COMMAND, MAIN).unwrap(), "newer.exe");
            assert!(keys.get(COMMAND, OURS).is_none() && keys.get(COMMAND, BEFORE).is_none());
        }
    }

    #[test]
    fn a_moved_app_registers_again() {
        let keys = with_another_app();
        let before = keys.0.borrow().clone();
        register(&keys, "old.exe").unwrap();
        register(&keys, "new.exe").unwrap();
        register(&keys, "new.exe").unwrap();
        assert_eq!(keys.get(COMMAND, MAIN).unwrap(), r#""new.exe" "%1""#);
        unregister(&keys).unwrap();
        assert_eq!(*keys.0.borrow(), before);
    }
}
