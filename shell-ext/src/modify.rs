//! "Modify..." leaf entry inside the Offspring root flyout.
//!
//! Mirror of `TrimCommand` — opens the Crop mini dialog rather than
//! kicking off an encode directly. Visible whenever ≥1 image or
//! video is selected and the tool is enabled in settings; the dialog itself
//! shows the preview and gathers the crop rectangle from the user.

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::*;

use crate::launch;
use crate::menu_rules::Entry;
use crate::presets::read_exe_path;
use crate::selection;
use crate::util::cotaskmem_wstr;

#[implement(IExplorerCommand)]
pub struct ModifyCommand;

impl ModifyCommand {
    pub fn new() -> Self {
        Self
    }
}

impl IExplorerCommand_Impl for ModifyCommand_Impl {
    fn GetTitle(&self, _items: Option<&IShellItemArray>) -> Result<PWSTR> {
        cotaskmem_wstr("Modify...")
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

    fn GetState(&self, items: Option<&IShellItemArray>, _okaysub: BOOL) -> Result<u32> {
        selection::tool_state(items, Entry::Any, |t| t.modify.enabled)
    }

    fn Invoke(&self, items: Option<&IShellItemArray>, _bind: Option<&IBindCtx>) -> Result<()> {
        let paths = launch::items_to_paths(items);
        launch::spawn_modify(&paths);
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}
