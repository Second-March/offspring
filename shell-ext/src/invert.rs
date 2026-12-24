//! "Invert" leaf entry inside the Offspring root flyout.
//!
//! Image-only: hidden unless a still is selected. The Rust backend also
//! rejects a selection that includes anything else with a clear error,
//! which is what someone sees who picks this with a video in the mix.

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
pub struct InvertCommand;

impl InvertCommand {
    pub fn new() -> Self {
        Self
    }
}

impl IExplorerCommand_Impl for InvertCommand_Impl {
    fn GetTitle(&self, _items: Option<&IShellItemArray>) -> Result<PWSTR> {
        cotaskmem_wstr("Invert")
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
        selection::tool_state(items, Entry::Stills, |t| t.invert.enabled)
    }

    fn Invoke(&self, items: Option<&IShellItemArray>, _bind: Option<&IBindCtx>) -> Result<()> {
        let paths = launch::items_to_paths(items);
        launch::spawn_invert(&paths);
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}
