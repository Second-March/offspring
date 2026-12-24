//! Work on its way from a right-click to the window that will run it.
//!
//! Explorer's classic menu starts one `offspring.exe` per selected file,
//! so a single action trickles in as many arrivals. They collect in
//! `incoming` until the debounce in `lib.rs` decides the burst is over;
//! each resulting job is then handed to the window opened for it and
//! stays keyed to that window's label. Two jobs can therefore overlap
//! freely — this used to be one global slot that the second right-click
//! overwrote while the first window might still be reading it.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use crate::ffmpeg::ModifySpec;
use crate::presets::Preset;

/// What the user picked from the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Preset(String),
    Custom,
    Merge,
    Grayscale,
    Compare,
    Overlay,
    Invert,
    MakeSquare,
    Modify,
    /// macOS Services: files chosen, action still to be picked.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Pick,
}

impl Action {
    /// Name of the tool the progress window should run straight away, in
    /// its own spelling. `None` for presets and for the dialogs, which
    /// put their parameters in the progress URL instead.
    fn direct_tool(&self) -> Option<&'static str> {
        match self {
            Action::Merge => Some("merge"),
            Action::Grayscale => Some("greyscale"),
            Action::Compare => Some("compare"),
            Action::Overlay => Some("overlay"),
            Action::Invert => Some("invert"),
            Action::MakeSquare => Some("make-square"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingJob {
    pub action: Action,
    pub files: Vec<String>,
    /// Settings chosen in the Custom dialog.
    pub custom_preset: Option<Preset>,
    /// Changes chosen in the Modify dialog.
    pub modify: Option<ModifySpec>,
}

impl PendingJob {
    pub fn new(action: Action, files: Vec<String>) -> Self {
        Self { action, files, custom_preset: None, modify: None }
    }
}

/// [`PendingJob`] as the progress window reads it.
#[derive(Serialize, Default)]
pub struct PendingJobInfo {
    pub files: Vec<String>,
    pub preset_id: Option<String>,
    pub custom_preset: Option<Preset>,
    pub tool: Option<&'static str>,
}

impl From<PendingJob> for PendingJobInfo {
    fn from(job: PendingJob) -> Self {
        Self {
            tool: match job.modify {
                Some(_) => Some("modify"),
                None => job.action.direct_tool(),
            },
            preset_id: match job.action {
                Action::Preset(id) => Some(id),
                _ => None,
            },
            files: job.files,
            custom_preset: job.custom_preset,
        }
    }
}

#[derive(Default)]
pub struct Incoming {
    pub jobs: Vec<PendingJob>,
    /// Asked for the main window: launched from Start, or the menu's
    /// "Offspring settings" entry.
    pub show_main: bool,
}

#[derive(Default)]
pub struct PendingState {
    incoming: Mutex<Incoming>,
    windows: Mutex<HashMap<String, PendingJob>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl PendingState {
    /// Add one arrival to the current burst. Arrivals for the same action
    /// merge into one job; a different action starts its own.
    pub fn enqueue(&self, action: Action, files: Vec<String>) {
        let mut incoming = lock(&self.incoming);
        if files.is_empty() {
            // Nothing to work on (a shortcut opened by double-click).
            incoming.show_main = true;
            return;
        }
        let at = match incoming.jobs.iter().position(|j| j.action == action) {
            Some(i) => i,
            None => {
                incoming.jobs.push(PendingJob::new(action, Vec::new()));
                incoming.jobs.len() - 1
            }
        };
        let queued = &mut incoming.jobs[at].files;
        for f in files {
            // A double-click on the menu entry sends the file twice.
            if !queued.contains(&f) {
                queued.push(f);
            }
        }
    }

    pub fn request_main_window(&self) {
        lock(&self.incoming).show_main = true;
    }

    /// Take everything that has arrived, leaving the slate clean for the
    /// next burst.
    pub fn take_incoming(&self) -> Incoming {
        std::mem::take(&mut *lock(&self.incoming))
    }

    pub fn has_incoming(&self) -> bool {
        let incoming = lock(&self.incoming);
        incoming.show_main || !incoming.jobs.is_empty()
    }

    pub fn assign(&self, window: &str, job: PendingJob) {
        lock(&self.windows).insert(window.to_string(), job);
    }

    pub fn for_window(&self, window: &str) -> Option<PendingJob> {
        lock(&self.windows).get(window).cloned()
    }

    pub fn update(&self, window: &str, change: impl FnOnce(&mut PendingJob)) {
        if let Some(job) = lock(&self.windows).get_mut(window) {
            change(job);
        }
    }

    pub fn forget(&self, window: &str) {
        lock(&self.windows).remove(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str) -> Action {
        Action::Preset(id.into())
    }

    #[test]
    fn a_burst_is_grouped_by_action_and_taken_once() {
        let state = PendingState::default();
        state.enqueue(preset("a"), vec!["1.mp4".into()]);
        state.enqueue(preset("b"), vec!["9.mp4".into()]);
        state.enqueue(preset("a"), vec!["2.mp4".into(), "1.mp4".into()]);
        assert!(state.has_incoming());

        let taken = state.take_incoming();
        let jobs: Vec<_> = taken.jobs.iter().map(|j| (j.action.clone(), j.files.join(","))).collect();
        assert_eq!(
            jobs,
            [(preset("a"), "1.mp4,2.mp4".to_string()), (preset("b"), "9.mp4".to_string())]
        );
        assert!(!taken.show_main);

        // The next right-click must not inherit any of it.
        assert!(!state.has_incoming());
        assert!(state.take_incoming().jobs.is_empty());
    }

    #[test]
    fn an_action_without_files_opens_the_main_window() {
        let state = PendingState::default();
        state.enqueue(Action::Merge, vec![]);
        let taken = state.take_incoming();
        assert!(taken.show_main && taken.jobs.is_empty());
    }

    #[test]
    fn each_window_keeps_its_own_job() {
        let state = PendingState::default();
        state.assign("progress-1", PendingJob::new(Action::Merge, vec!["a".into()]));
        state.assign("progress-2", PendingJob::new(preset("x"), vec!["b".into()]));
        let first: PendingJobInfo = state.for_window("progress-1").unwrap().into();
        let second: PendingJobInfo = state.for_window("progress-2").unwrap().into();
        assert_eq!((first.tool, first.preset_id), (Some("merge"), None));
        assert_eq!((second.tool, second.preset_id.as_deref()), (None, Some("x")));
        state.forget("progress-1");
        assert!(state.for_window("progress-1").is_none());
    }
}
