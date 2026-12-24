//! "Update available" leaf entry, only there while the app knows of a newer
//! version. The app looks for one (`src-tauri/src/update_notice.rs`), keeps
//! the answer in `update.json` and clears it once the update is installed;
//! this only reads it. The command opens the app, whatever is selected.

use serde::Deserialize;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::*;

use crate::launch;
use crate::presets::read_exe_path;
use crate::util::cotaskmem_wstr;

#[derive(Deserialize)]
struct Memory {
    found: Option<Found>,
}

#[derive(Deserialize)]
struct Found {
    latest: String,
}

fn version_in(json: &str) -> Option<String> {
    let version = serde_json::from_str::<Memory>(json).ok()?.found?.latest;
    (!version.is_empty()).then_some(version)
}

#[implement(IExplorerCommand)]
pub struct UpdateCommand {
    version: String,
}

impl UpdateCommand {
    /// The entry, if there is an update to tell about.
    pub fn if_any() -> Option<IExplorerCommand> {
        let path = dirs::data_dir()?.join("Offspring").join("update.json");
        let version = version_in(&std::fs::read_to_string(path).ok()?)?;
        Some(Self { version }.into())
    }
}

impl IExplorerCommand_Impl for UpdateCommand_Impl {
    fn GetTitle(&self, _items: Option<&IShellItemArray>) -> Result<PWSTR> {
        // Same words as the classic menu (context_menu.rs).
        cotaskmem_wstr(&format!("Update available ({})", self.version))
    }

    fn GetIcon(&self, _items: Option<&IShellItemArray>) -> Result<PWSTR> {
        match read_exe_path() {
            Some(exe) => cotaskmem_wstr(&format!("{exe},0")),
            None => Err(E_NOTIMPL.into()),
        }
    }

    fn GetToolTip(&self, _items: Option<&IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(GUID::zeroed())
    }

    fn GetState(&self, _items: Option<&IShellItemArray>, _okaysub: BOOL) -> Result<u32> {
        Ok(ECS_ENABLED.0 as u32)
    }

    fn Invoke(&self, _items: Option<&IShellItemArray>, _bind: Option<&IBindCtx>) -> Result<()> {
        launch::spawn_update();
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::version_in;

    #[test]
    fn only_there_when_an_update_was_found() {
        let found = r#"{"next_check": 5, "found": {"current": "0.6.0", "latest": "0.7.0", "update_available": true}}"#;
        assert_eq!(version_in(found).as_deref(), Some("0.7.0"));
        for none in [r#"{"next_check": 5, "found": null}"#, r#"{"found": {"latest": ""}}"#, "{}", "", "{\"fou"] {
            assert_eq!(version_in(none), None, "{none}");
        }
    }
}
