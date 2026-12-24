// `bootstrap` (FFmpeg download) and `updates` (in-app updater) are
// HTTP-using modules. In the `studio` build, their public functions
// become no-op / "feature disabled" stubs while the network code
// itself is compiled out via internal `#[cfg(not(feature = "studio"))]`
// gating. Same module names exist in both builds so generate_handler!
// can list the commands once.
mod bootstrap;
mod cli;
mod commands;
mod debug_log;
mod defaults;
#[cfg(test)]
mod e2e;
mod encoder;
mod ffmpeg;
mod hdr;
mod heic;
mod integration;
mod jobs;
mod natural;
mod paths;
mod pending;
mod presets;
mod sequence;
#[cfg(windows)]
mod single_instance;
#[cfg(not(feature = "studio"))]
mod update_notice;
mod updates;

use clap::Parser;
use cli::{Cli, Command};
use pending::{Action, PendingState};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;

/// Rolling debounce window. Each incoming CLI arrival resets the deadline;
/// the window is only opened after this much quiet time. Tuned by ear —
/// long enough that Explorer's per-file process spawn (seen at ~30–80 ms
/// per file on SSDs) doesn't miss the end of a batch, short enough not to
/// feel laggy on a single-file click.
const BATCH_DEBOUNCE: Duration = Duration::from_millis(500);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // `args()` PANICS on an argument that isn't valid Unicode, and it
    // does so before anything has had a chance to run — no log line, no
    // window, no argv forwarded to the primary instance. Explorer hands
    // us whatever the user's filenames actually contain (a lone
    // surrogate from a file created by a misbehaving tool is enough), so
    // this is reachable from a right-click on the wrong file. `args_os`
    // never panics; lossy-converting keeps the debug dump readable.
    let raw_argv: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // Redact file paths in the log dump — argv from a right-click drops
    // the absolute paths of every selected file, which is more
    // information than the debug log should retain. `redact_argv` keeps
    // the verb names and flags but collapses paths to `…/<filename>`.
    dlog!("run() enter; argv={:?}", debug_log::redact_argv(&raw_argv));

    let args = Cli::parse();
    // Not the parsed command itself: it carries every selected path in
    // full, which is exactly what `redact_argv` just took out.

    // Headless fast-paths — do not start the Tauri event loop. These
    // complete synchronously and exit before single-instance / debounce
    // machinery would matter.
    match &args.command {
        Some(Command::FirstRun) => {
            dlog!("FirstRun fast-path");
            // The installer runs `first-run` on every install AND every
            // upgrade, so this path sees existing users' data. Reading
            // presets.json can fail for reasons that are recoverable by
            // hand (a truncated tail, one bad character); writing
            // defaults straight over it, as this used to, destroyed the
            // only copy. Set the bad file aside first so it can be
            // salvaged, and only then seed defaults.
            let ps = match presets::load_presets() {
                Ok(ps) => ps,
                Err(e) => {
                    let path = paths::presets_path().ok();
                    let moved = path.as_deref().and_then(presets::quarantine_unreadable);
                    dlog!(
                        "FirstRun: presets unreadable ({e:#}); kept a copy at {:?}, seeding defaults",
                        moved
                    );
                    defaults::default_presets()
                }
            };
            let _ = presets::save_presets(&ps);
            // The installer runs this, so the update may just have happened.
            #[cfg(not(feature = "studio"))]
            if let Ok(settings) = presets::load_settings() {
                update_notice::tidy(&settings);
            }
            sync_menus(&ps);
            #[cfg(windows)]
            let _ = integration::modern_menu::forget_old_certificates();
            return;
        }
        Some(Command::Cleanup) => {
            dlog!("Cleanup fast-path");
            let _ = integration::cleanup_all();
            return;
        }
        _ => {}
    }

    // Singleton + argv forwarding (Windows only; Offspring is Windows-only
    // but the cfg gates this so non-Windows dev builds still compile).
    //
    // Crucial: this runs BEFORE `tauri::Builder::default().run(...)` boots
    // tao. Tauri's runtime creates a hidden message-pump window on
    // Windows during init, which briefly flashed on screen for every
    // secondary instance under the old `tauri-plugin-single-instance`
    // arrangement (the plugin only short-circuited AFTER the runtime
    // was up). Doing the IPC ourselves up here makes secondaries exit
    // cleanly with no UI side effects whatsoever.
    //
    // We ALSO start the IPC listener thread right here — before Tauri
    // Builder runs. A multi-file right-click via the classic context
    // menu fires N offspring.exe processes in rapid succession; the
    // secondaries that race ahead of the primary's setup() would
    // otherwise find no pipe to forward to and silently drop their
    // argv after the connect-retry budget expired. The listener
    // queues incoming argv into an mpsc channel; the primary's setup()
    // spins up a processor thread that drains the channel and feeds
    // each forwarded invocation through `merge_pending` + the debounce
    // clock. Bridging via the channel decouples "I can accept argv
    // now" (early, no AppHandle needed) from "I can dispatch argv
    // through Tauri state" (only after setup() runs).
    //
    // `_primary_guard` must stay in scope for the rest of run() — it
    // owns the mutex handle that proves we're the primary.
    #[cfg(windows)]
    let (argv_tx, argv_rx) = std::sync::mpsc::channel::<Vec<String>>();
    #[cfg(windows)]
    let argv_rx = std::sync::Mutex::new(Some(argv_rx));
    #[cfg(windows)]
    let mut forward_failures = 0;
    #[cfg(windows)]
    let _primary_guard = loop {
        match single_instance::try_become_primary() {
            Ok(Some(guard)) => {
                dlog!("singleton: acquired primary mutex");
                // Start the listener IMMEDIATELY. Anything that arrives
                // before setup() runs is buffered in the channel and
                // drained when the processor thread comes up.
                let argv_tx_for_listener = argv_tx.clone();
                single_instance::start_listener(move |argv| {
                    let _ = argv_tx_for_listener.send(argv);
                });
                dlog!("singleton: pipe listener spawned");
                break Some(guard);
            }
            Ok(None) => {
                dlog!("singleton: another primary exists; forwarding argv and exiting");
                match single_instance::forward_argv_to_primary(&raw_argv) {
                    Ok(()) => std::process::exit(0),
                    // The primary was on its way out: its mutex was still
                    // there but nobody answered. Exiting here dropped the
                    // user's click without a trace. The mutex goes when
                    // that process does, so go round again and take over.
                    // Each attempt spends ~0.5s on connect retries.
                    Err(e) => {
                        dlog!("singleton: forward failed: {:#}", e);
                        forward_failures += 1;
                        if forward_failures >= 10 {
                            std::process::exit(1);
                        }
                    }
                }
            }
            Err(e) => {
                dlog!("singleton: mutex check error: {:#}; degrading to primary", e);
                break None;
            }
        }
    };
    // Drop the original Sender so the receiver's iterator terminates
    // when no listener clones remain. (We don't actually rely on
    // termination — the listener thread runs forever — but cleaning up
    // the unused clone is good hygiene.)
    #[cfg(windows)]
    drop(argv_tx);

    // Activity clock: updated whenever a new CLI-arg bundle arrives
    // (primary start OR secondary instance forwarded by the plugin).
    // The debounce watcher in setup() waits until this has been quiet
    // for BATCH_DEBOUNCE before opening a window.
    let last_arrival: Arc<Mutex<Instant>> = Arc::new(Mutex::new(Instant::now()));
    let initial_command = args.command.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(PendingState::default())
        .invoke_handler(tauri::generate_handler![
            commands::list_presets,
            commands::save_presets,
            commands::save_presets_json,
            commands::reset_presets_to_defaults,
            commands::get_settings,
            commands::save_settings,
            commands::ffmpeg_status,
            commands::download_ffmpeg,
            commands::get_build_variant,
            commands::get_platform,
            commands::show_main_window,
            commands::pick_run_preset,
            commands::pick_run_tool,
            commands::get_custom_last,
            commands::save_custom_last,
            commands::sync_integrations,
            commands::restart_explorer,
            commands::setup_modern_menu,
            commands::open_data_folder,
            commands::open_log_folder,
            commands::open_external_url,
            commands::cancel_encode,
            commands::is_macos_service_enabled,
            commands::pick_watermark_file,
            commands::encode,
            commands::encode_merge,
            commands::encode_grayscale,
            commands::encode_compare,
            commands::encode_compare_grid,
            commands::encode_overlay,
            commands::encode_invert,
            commands::encode_make_square,
            commands::encode_modify,
            commands::become_toast,
            commands::prepare_modify,
            commands::media_info,
            commands::extract_preview_frame,
            commands::make_preview_clip,
            commands::save_frame,
            commands::get_pending_job,
            commands::prepare_custom_encode,
            updates::check_for_updates,
            #[cfg(not(feature = "studio"))]
            update_notice::get_update_notice,
            updates::get_app_version,
            updates::download_update,
            updates::install_update,
        ])
        .setup(move |app| {
            dlog!("setup() enter (primary)");
            let handle = app.handle().clone();

            // First-run-if-needed: seed defaults + sync right-click menus
            // when the presets file does not exist yet.
            if let Ok(path) = paths::presets_path() {
                if !path.exists() {
                    dlog!("first-run: seeding defaults + sync_all");
                    let ps = defaults::default_presets();
                    let _ = presets::save_presets(&ps);
                    sync_menus(&ps);
                }
            }

            std::thread::spawn(paths::clean_tmp_dir);

            // macOS Services integration. Registers our service provider
            // with NSApp so the "Offspring…" entry in Finder's
            // right-click → Services submenu dispatches into the app.
            // Idempotent + main-thread-only; safe to call from setup().
            #[cfg(target_os = "macos")]
            {
                integration::services_mac::register(&handle);
            }

            // Seed pending state with the primary's own command and start
            // the debounce clock. If this is a multi-file right-click,
            // more args will land via the single_instance listener
            // (registered below) before the debounce fires.
            merge_pending(&handle, initial_command.clone());
            *last_arrival.lock().unwrap() = Instant::now();

            // Drain the IPC channel started before Tauri Builder ran.
            // The listener has been buffering argv from secondaries
            // since the moment we acquired the mutex; this thread
            // reads them in arrival order and applies the same logic
            // that used to live inline in the listener callback:
            // new-batch detection, CLI parse, merge_pending, arrival
            // clock update.
            #[cfg(windows)]
            {
                let handle_for_listener = handle.clone();
                let last_arrival_for_listener = last_arrival.clone();
                // Take ownership of the receiver — we hold it in an
                // Option<Mutex> at the run() level so the move closure
                // can extract it once. (mpsc::Receiver is !Sync so we
                // can't share it with other threads anyway.)
                let argv_rx = argv_rx
                    .lock()
                    .unwrap()
                    .take()
                    .expect("argv receiver should still be available");
                std::thread::spawn(move || {
                    dlog!("ipc processor thread spawned");
                    for argv in argv_rx {
                        dlog!("ipc processor: secondary argv={:?}", debug_log::redact_argv(&argv));
                        match Cli::try_parse_from(&argv) {
                            Ok(cli) => {
                                merge_pending(&handle_for_listener, cli.command);
                                *last_arrival_for_listener.lock().unwrap() = Instant::now();
                            }
                            Err(e) => {
                                dlog!("  secondary PARSE FAILED: {}", e);
                            }
                        }
                    }
                });
            }

            // Long-lived debounce watcher: waits (cheap sleeps) for any
            // new CLI arrival newer than our last dispatch, then debounces
            // BATCH_DEBOUNCE of quiet before hopping to the main event-loop
            // thread to open a window. Stays alive for the life of the
            // process so that future secondary arrivals (e.g. a later
            // right-click when the primary is already running but idle)
            // still trigger a window open.
            //
            // Tauri 2's `WebviewWindowBuilder::build()` silently no-ops
            // when called from an arbitrary worker thread — that's how
            // 0.3.30 shipped "no window opens, not even for single
            // files." `run_on_main_thread` fixes that.
            let handle_for_thread = handle.clone();
            let last_arrival_for_thread = last_arrival.clone();
            std::thread::spawn(move || {
                dlog!("debounce thread spawned (long-lived)");
                let mut dispatched: Option<Instant> = None;
                loop {
                    // Wait for an arrival we haven't dispatched yet.
                    // Compared by identity, not "newer than the time we
                    // last opened a window": an arrival landing while that
                    // window was opening predated the timestamp, and sat
                    // there unnoticed until the next right-click.
                    while dispatched == Some(*last_arrival_for_thread.lock().unwrap()) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    dlog!("debounce: new arrival detected, starting quiet wait");

                    // Wait until BATCH_DEBOUNCE of quiet has elapsed.
                    loop {
                        let arrival = *last_arrival_for_thread.lock().unwrap();
                        if arrival.elapsed() >= BATCH_DEBOUNCE {
                            dispatched = Some(arrival);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    dlog!("debounce elapsed; dispatching to main thread");

                    let handle_for_main = handle_for_thread.clone();
                    match handle_for_thread.run_on_main_thread(move || {
                        open_pending_windows(&handle_for_main);
                    }) {
                        Ok(_) => dlog!("run_on_main_thread dispatch OK"),
                        Err(e) => dlog!("run_on_main_thread dispatch FAILED: {}", e),
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(state) = window.try_state::<PendingState>() {
                    state.forget(window.label());
                }
                // Nobody is left to see the result, or to stop it.
                jobs::cancel(window.label());
            }
        })
        .build(tauri::generate_context!())
        .unwrap_or_else(|e| {
            dlog!("tauri build() FAILED: {:#}", e);
            panic!("error while building tauri application: {e}");
        })
        .run(|app, event| {
            // Tauri quits when the last window closes, and for a
            // right-click job the progress toast IS the last window.
            // Pressing ✕ therefore ended the process before the encode
            // thread had seen the cancel, leaving a truncated file (and
            // sometimes a live ffmpeg) behind; closing a finished toast
            // while the next right-click was still debouncing threw that
            // job away. Stay up until both are dealt with —
            // `exit_if_idle` quits once they are. An explicit exit
            // carries a code and is never held up.
            match event {
                tauri::RunEvent::ExitRequested { code: None, api, .. } => {
                    let waiting = app.state::<PendingState>().has_incoming();
                    if waiting || jobs::active() > 0 {
                        api.prevent_exit();
                    }
                }
                tauri::RunEvent::Exit => heic::forget_shared(),
                _ => {}
            }
        });
    dlog!("tauri run() returned (event loop exited cleanly)");
}

/// Bring the right-click menus in line with the user's settings, or leave
/// them alone when the settings can't be read. Guessing the defaults here
/// would unregister whatever the user had switched on.
fn sync_menus(ps: &[presets::Preset]) {
    match presets::load_settings() {
        Ok(settings) => {
            if let Err(e) = integration::sync_all(ps, &settings) {
                dlog!("menu sync failed: {e:#}");
            }
        }
        Err(e) => dlog!("settings unreadable ({e:#}); menus left as they are"),
    }
}

/// Add an incoming `Command` to the current burst. Called for both the
/// primary's own arguments and every secondary instance's. Files for the
/// same action accumulate, so a multi-file right-click ends up with the
/// full selection by the time the debounce fires.
fn merge_pending(handle: &tauri::AppHandle, cmd: Option<Command>) {
    let Some(state) = handle.try_state::<PendingState>() else {
        dlog!("merge_pending: PendingState not yet managed (early secondary?)");
        return;
    };
    let (action, files): (Action, Vec<PathBuf>) = match cmd {
        Some(Command::Preset { id, files }) => (Action::Preset(id), files),
        Some(Command::Merge { files }) => (Action::Merge, files),
        Some(Command::Grayscale { files }) => (Action::Grayscale, files),
        Some(Command::Compare { files }) => (Action::Compare, files),
        Some(Command::Overlay { files }) => (Action::Overlay, files),
        Some(Command::Custom { files }) => (Action::Custom, files),
        Some(Command::Invert { files }) => (Action::Invert, files),
        Some(Command::MakeSquare { files }) => (Action::MakeSquare, files),
        Some(Command::Modify { files }) => (Action::Modify, files),
        // Trimming moved into Modify. The verb stays for menu entries
        // written by an earlier version.
        Some(Command::Trim { files }) => (Action::Modify, files),
        // FirstRun / Cleanup are the headless fast-paths handled in
        // `run()` and never reach here. A plain launch and "Offspring
        // settings" both want the main window.
        Some(Command::Update) => {
            dlog!("merge_pending: update requested");
            state.request_main_window();
            // For a main window that is already open and had it dismissed. A
            // new one shows it anyway.
            let _ = tauri::Emitter::emit(handle, "show-update", ());
            return;
        }
        Some(Command::Settings | Command::FirstRun | Command::Cleanup) | None => {
            dlog!("merge_pending: main window requested");
            state.request_main_window();
            return;
        }
    };
    dlog!("merge_pending: {action:?} +files={}", files.len());
    state.enqueue(action, files.iter().map(|p| p.display().to_string()).collect());
}

/// Open a window for everything that has arrived since the last burst.
/// Runs on the main thread. Nothing waiting is normal: a late arrival can
/// be picked up by the dispatch before its own.
fn open_pending_windows(handle: &tauri::AppHandle) {
    let incoming = handle.state::<PendingState>().take_incoming();
    if incoming.show_main {
        if let Err(e) = commands::open_main_window(handle) {
            dlog!("open_main_window FAILED: {e:#}");
        }
    }
    for job in incoming.jobs {
        let what = format!("{:?}, {} file(s)", job.action, job.files.len());
        match commands::open_window_for(handle, job) {
            Ok(()) => dlog!("opened a window for {what}"),
            Err(e) => dlog!("opening a window for {what} FAILED: {e:#}"),
        }
    }
    // Only matters if every window above failed to open.
    commands::exit_if_idle(handle);
}
