//! Command-line interface for skim fuzzy finder.
//!
//! This binary provides the `sk` command-line tool for fuzzy finding and filtering.
#![cfg_attr(coverage, allow(unused_features), feature(coverage_attribute))]

extern crate clap;
extern crate env_logger;
extern crate log;
extern crate shlex;
extern crate skim;

use eyre::{Result, eyre};
use log::trace;
#[cfg(feature = "listen")]
use skim::binds::parse_action_chain;
use skim::reader::CommandCollector;
use std::fs::File;
use std::io;
use std::io::{BufReader, BufWriter, IsTerminal, Write};

use skim::item::MatchedItem;
use skim::prelude::*;
use skim::tui::item_list::ItemList;

fn is_popup_child() -> bool {
    #[cfg(unix)]
    return skim::popup::is_popup_child();
    #[cfg(not(unix))]
    return false;
}

fn init_logger(opts: &SkimOptions) {
    let target = if let Some(ref log_file) = opts.log_file.as_ref().or(std::env::var("SKIM_LOG_FILE").ok().as_ref()) {
        env_logger::Target::Pipe(Box::new(File::create(log_file).expect("Failed to create log file")))
    } else if is_popup_child() {
        if opts.filter.is_some() {
            env_logger::Target::Stderr
        } else {
            // Popup stdout carries results and stderr carries the TUI.
            env_logger::Target::Pipe(Box::new(io::sink()))
        }
    } else {
        env_logger::Target::Stdout
    };

    let env_var = "SKIM_LOG";

    let format = |buf: &mut env_logger::fmt::Formatter, record: &log::Record<'_>| {
        writeln!(
            buf,
            "[{} {} {} ({}:{})] [{}/{:?}] {}",
            buf.timestamp_nanos(),
            record.level().as_str(),
            record.module_path().unwrap_or("sk"),
            record.file().unwrap_or_default(),
            record.line().unwrap_or_default(),
            std::thread::current().name().unwrap_or("?"),
            std::thread::current().id(),
            record.args()
        )
    };

    if let Some(level) = opts.log_level {
        env_logger::builder()
            .filter_level(level)
            .parse_env(env_var)
            .target(target)
            .format(format)
            .init();
    } else {
        env_logger::builder()
            .parse_env(env_var)
            .target(target)
            .format(format)
            .init();
    }
}

//------------------------------------------------------------------------------
fn main() -> Result<()> {
    let mut opts = SkimOptions::from_env().unwrap_or_else(|e| {
        e.exit();
    });
    init_logger(&opts);

    // Build the options after setting the log target
    opts = opts.build();
    trace!("Command line: {:?}", std::env::args());

    // Shell completion scripts
    if let Some(shell) = opts.shell {
        // Generate completion script directly to stdout
        skim::shell::generate_completions(&shell, &mut std::io::stdout());
        if opts.shell_bindings {
            skim::shell::generate_key_bindings(&shell, &mut std::io::stdout())?;
        }
        return Ok(());
    }
    // Man page
    if opts.man {
        crate::manpage::generate(&mut std::io::stdout())?;
        return Ok(());
    }

    #[cfg(feature = "listen")]
    if let Some(remote) = opts.remote {
        let mut stream = skim::ipc_connect(&remote)?;
        let mut action_chain = String::new();
        loop {
            action_chain.clear();
            let len = std::io::stdin().read_line(&mut action_chain)?;
            log::debug!("Got line {} from stdin", action_chain.trim());
            if len == 0 {
                break;
            }
            let actions = parse_action_chain(action_chain.trim())?;
            for act in actions {
                stream.write_all(format!("{}\n", ron::ser::to_string(&act)?).as_bytes())?;
                log::debug!("Sent action {act:?} to listener");
            }
        }
        return Ok(());
    }

    match sk_main(opts) {
        Ok(exit_code) => std::process::exit(exit_code),
        Err(err) => match err.downcast_ref::<clap::error::Error>() {
            Some(e) => e.exit(),
            None => Err(eyre!(err)),
        },
    }
}

/// Returns `None` if the popup should not open, otherwise run the popup and return the result
#[cfg(unix)]
#[allow(clippy::option_option)]
fn check_and_run_popup(opts: &SkimOptions) -> Option<Option<SkimOutput>> {
    if opts.popup.is_some() && popup::check_env() {
        Some(crate::popup::run_with(opts))
    } else {
        None
    }
}
#[cfg(not(unix))]
#[allow(clippy::option_option)]
fn check_and_run_popup(_opts: &SkimOptions) -> Option<Option<SkimOutput>> {
    None
}

fn sk_main(mut opts: SkimOptions) -> Result<i32> {
    let reader_opts = SkimItemReaderOption::from_options(&opts);
    let cmd_collector = Rc::new(RefCell::new(SkimItemReader::new(reader_opts)));
    opts.cmd_collector = cmd_collector.clone() as Rc<RefCell<dyn CommandCollector>>;

    let cmd_history = opts.cmd_history.clone();
    let cmd_history_size = opts.cmd_history_size;
    let cmd_history_file = opts.cmd_history_file.clone();

    let query_history = opts.query_history.clone();
    let history_size = opts.history_size;
    let history_file = opts.history_file.clone();
    //------------------------------------------------------------------------------
    let popup_child = is_popup_child();
    let bin_options = BinOptions::from_opts(&opts).with_popup_protocol(popup_child);

    //------------------------------------------------------------------------------
    // output

    let mut filtered = None;
    let popup_result = check_and_run_popup(&opts);
    let opened_popup = popup_result.is_some();
    let Some(result) = popup_result.unwrap_or_else(|| {
        // read from pipe or command
        let rx_item = if io::stdin().is_terminal() || (opts.interactive && opts.cmd.is_some()) {
            None
        } else {
            #[allow(clippy::bufreader_stdin)]
            let rx_item = cmd_collector.borrow().of_bufread(BufReader::new(std::io::stdin()));
            Some(rx_item)
        };
        // A custom format can reference the entire selection with {+}.
        let write_matches = opts.filter.is_some() && opts.output_format.is_none();
        let popup_filter = popup_child && opts.filter.is_some();
        let print_current = opts.print_current || popup_filter;
        let mut skim = Skim::run_until_exit(opts, rx_item).ok()?;
        if write_matches {
            filtered = Some(std::mem::take(&mut skim.app_mut().item_list));
        }
        let mut output = skim.output();
        if print_current && let Some(matches) = &filtered {
            output.current = first_enabled(matches);
        } else if popup_filter {
            output.current = output.selected_items.first().cloned();
        }
        Some(output)
    }) else {
        return Ok(135);
    };
    log::debug!("result: {result:?}");

    if result.is_abort {
        return Ok(130);
    }

    // Decided before writing so that the exit status does not depend on whether the output got through.
    let empty = is_output_empty(filtered.as_ref(), &result);
    // Use a large BufWriter to batch all writes into a few syscalls
    // instead of one syscall per item (Rust's default LineWriter flushes on \n).
    let written = write_results(
        &mut BufWriter::with_capacity(1 << 20, io::stdout().lock()),
        filtered.as_ref(),
        &result,
        &bin_options,
    );
    match written {
        Ok(()) => {}
        // The reader of the output (e.g. `head -1`) stopped reading, which is not a failure.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => {}
        Err(err) => return Err(err.into()),
    }

    // The popup child saves history from its own, more recent snapshot.
    if opened_popup {
        return Ok(i32::from(empty));
    }

    //------------------------------------------------------------------------------
    // write the history with latest item
    if let Some(file) = history_file {
        let limit = history_size;
        write_history_to_file(&query_history, &result.query, limit, &file)?;
    }

    if let Some(file) = cmd_history_file {
        let limit = cmd_history_size;
        write_history_to_file(&cmd_history, &result.cmd, limit, &file)?;
    }

    Ok(i32::from(empty))
}

/// The first match that is not disabled.
fn first_enabled(matches: &ItemList) -> Option<MatchedItem> {
    (0..matches.len())
        .filter_map(|pos| matches.get(pos))
        .find(|item| !item.item.disabled())
}

/// Whether no item is output, which makes `sk` exit with status 1.
/// `filtered` holds the matches of the filter mode, which replace the selected items.
fn is_output_empty(filtered: Option<&ItemList>, result: &SkimOutput) -> bool {
    filtered.map_or(result.selected_items.is_empty(), |matches| {
        first_enabled(matches).is_none()
    })
}

fn write_results(
    out: &mut impl Write,
    filtered: Option<&ItemList>,
    result: &SkimOutput,
    bin_options: &BinOptions,
) -> io::Result<()> {
    result.write_output(out, bin_options)?;
    if let Some(matches) = filtered {
        bin_options.write_matches(out, matches)?;
    }
    out.flush()
}

fn write_history_to_file(
    orig_history: &[String],
    latest: &str,
    limit: usize,
    filename: &str,
) -> Result<(), std::io::Error> {
    if orig_history.len() <= limit && orig_history.last().map(String::as_str) == Some(latest) {
        // no point of having at the end of the history 5x the same command...
        return Ok(());
    }
    let mut history = orig_history.to_vec();
    if !latest.trim().is_empty() && history.last().map(String::as_str) != Some(latest) {
        history.push(latest.to_string());
    }
    let start_index = history.len().saturating_sub(limit);

    let file = File::create(filename)?;
    let mut file = BufWriter::new(file);
    file.write_all(history[start_index..].join("\n").as_bytes())?;
    Ok(())
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use skim::item::{ItemPool, MatchEntry, RankBuilder};

    struct TestItem {
        text: &'static str,
        disabled: bool,
    }

    impl SkimItem for TestItem {
        fn text(&self) -> Cow<'_, str> {
            Cow::Borrowed(self.text)
        }
        fn disabled(&self) -> bool {
            self.disabled
        }
    }

    /// A list of items named `a`, `b`, `c`... with the given disabled states.
    fn item_list(disabled: &[bool]) -> ItemList {
        let items = ["a", "b", "c"].into_iter().zip(disabled);
        let pool = Arc::new(ItemPool::new());
        pool.append(
            items
                .map(|(text, &disabled)| Arc::new(TestItem { text, disabled }) as Arc<dyn SkimItem>)
                .collect(),
        );
        let mut entries = (0..disabled.len())
            .map(|index| {
                let rank = Rank {
                    index: i32::try_from(index).unwrap(),
                    ..Rank::default()
                };
                MatchEntry::new(&rank, &RankBuilder::default())
            })
            .collect();
        let mut list = ItemList::default();
        list.append(&pool, &mut entries);
        assert_eq!(list.len(), disabled.len());
        list
    }

    fn output(selected: &[&'static str]) -> SkimOutput {
        SkimOutput {
            final_event: Event::Action(Action::Accept(None)),
            is_abort: false,
            final_key: crossterm::event::KeyCode::Null.into(),
            query: "query".to_string(),
            cmd: String::new(),
            selected_items: selected
                .iter()
                .enumerate()
                .map(|(index, &text)| MatchedItem::new(Arc::new(text), index, 0))
                .collect(),
            current: None,
            header: String::new(),
        }
    }

    #[test]
    fn filtered_output_is_empty_without_enabled_matches() {
        let bin_options = BinOptions::from_opts(&SkimOptions::default());
        for (disabled, first, written) in [
            (&[][..], None, ""),
            (&[true], None, ""),
            (&[true, true, true], None, ""),
            (&[false], Some("a"), "a\n"),
            (&[false, true], Some("a"), "a\n"),
            (&[true, false], Some("b"), "b\n"),
            (&[true, true, false], Some("c"), "c\n"),
            (&[false, true, false], Some("a"), "a\nc\n"),
        ] {
            let matches = item_list(disabled);
            let current = first_enabled(&matches);
            assert_eq!(
                current.as_ref().map(|item| item.text()).as_deref(),
                first,
                "{disabled:?}"
            );

            let mut out = Vec::new();
            write_results(&mut out, Some(&matches), &output(&[]), &bin_options).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), written, "{disabled:?}");

            // The status must agree with the number of matches that are written.
            let count = bin_options.write_matches(&mut io::sink(), &matches).unwrap();
            let empty = is_output_empty(Some(&matches), &output(&[]));
            assert_eq!(empty, count == 0, "{disabled:?}");
            assert_eq!(empty, first.is_none(), "{disabled:?}");
        }
    }

    #[test]
    fn output_without_filter_is_empty_without_selection() {
        assert!(is_output_empty(None, &output(&[])));
        assert!(!is_output_empty(None, &output(&["a"])));
        // An item with an empty text is still an item.
        assert!(!is_output_empty(None, &output(&[""])));
    }

    #[test]
    fn filtered_matches_take_precedence_over_selection() {
        assert!(is_output_empty(Some(&item_list(&[])), &output(&["a"])));
        assert!(!is_output_empty(Some(&item_list(&[false])), &output(&[])));
    }

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn write_history_appends_latest_entry() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hist");
        let file_str = file.to_str().unwrap();
        write_history_to_file(&["a".to_string(), "b".to_string()], "c", 10, file_str).unwrap();
        assert_eq!(read(&file), "a\nb\nc");
    }

    #[test]
    fn write_history_skips_duplicate_of_last() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hist");
        let file_str = file.to_str().unwrap();
        // The latest equals the last entry → nothing is written, no file created.
        write_history_to_file(&["a".to_string(), "b".to_string()], "b", 10, file_str).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn write_history_truncates_to_limit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hist");
        let file_str = file.to_str().unwrap();
        // limit 2 with 3 existing + 1 new keeps only the newest entries.
        write_history_to_file(&["a".to_string(), "b".to_string(), "c".to_string()], "d", 2, file_str).unwrap();
        assert_eq!(read(&file), "c\nd");
    }

    #[test]
    fn write_history_empty_latest_does_not_count_towards_limit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hist");
        let file_str = file.to_str().unwrap();
        // An empty latest adds 0 to the length, so no truncation occurs at limit 3.
        write_history_to_file(&["a".to_string(), "b".to_string(), "c".to_string()], "", 3, file_str).unwrap();
        assert_eq!(read(&file), "a\nb\nc");
    }

    #[test]
    fn write_history_enforces_zero_and_reduced_limits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hist");
        let history = ["a".to_string(), "b".to_string()];
        for (latest, limit, expected) in [("c", 0, ""), ("", 0, ""), ("b", 0, ""), ("b", 1, "b")] {
            write_history_to_file(&history, latest, limit, file.to_str().unwrap()).unwrap();
            assert_eq!(read(&file), expected, "latest={latest:?}, limit={limit}");
        }
    }
}
