//! Command-line interface, compatible with google-java-format's.

use javafmt::{CharRange, FormatError, Options, Style, text};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const VERSION: &str = concat!(
    "javafmt: Version ",
    env!("CARGO_PKG_VERSION"),
    " (compatible with google-java-format 2.0.0)"
);

const USAGE: &str = "
Usage: javafmt [options] file(s)

Options:
  -i, -r, -replace, --replace
    Send formatted output back to files, not stdout.
  -
    Format stdin -> stdout
  --assume-filename, -assume-filename
    File name to use for diagnostics when formatting standard input (default is <stdin>).
  --google-style, -google-style
    Use Google Style (2-space indentation). This is the default; if both --aosp and
    --google-style are given, the last one wins.
  --aosp, -aosp, -a
    Use AOSP style instead of Google Style (4-space indentation).
  --style
    Use the given style, either \"google\" or \"aosp\". This is equivalent to
    --google-style and --aosp, respectively. If multiple style options are given, the last one wins.
  --max-line-length
    Maximum line length (default is 100).
  --fix-imports-only
    Fix import order and remove any unused imports, but do no other formatting.
  --skip-sorting-imports
    Do not fix the import order. Unused imports will still be removed.
  --skip-removing-unused-imports
    Do not remove unused imports. Imports will still be sorted.
  --skip-reflowing-long-strings
    Do not reflow string literals that exceed the column limit.
  --skip-javadoc-formatting
    Do not reformat javadoc.
  --skip-reordering-modifiers
    Do not reorder modifiers into the JLS-recommended order.
  --cleanup[=(true|false)]
    Enables non-whitespace cleanups, such as removing redundant semicolons (default is true).
  --dry-run, -n
    Prints the paths of the files whose contents would change if the formatter were run normally.
  --set-exit-if-changed
    Return exit code 1 if there are any formatting changes.
  --lines, -lines, --line, -line
    Line range(s) to format, e.g. the first 5 lines are 1:5 (1-based; default is all).
  --offset, -offset
    Character offset to format (0-based; default is all).
  --length, -length
    Character length to format.
  --help, -help, -h
    Print this usage statement.
  --version, -version, -v
    Print the version.
  @<filename>
    Read options and filenames from file.

If -i is given with -, the result is sent to stdout.
The --lines, --offset, and --length flags may be given more than once.
The --offset and --length flags must be given an equal number of times.
If --lines, --offset, or --length are given, only one file (or -) may be given.

";

#[derive(Default)]
struct Params {
    files: Vec<String>,
    in_place: bool,
    lines: Vec<(usize, usize)>,
    offsets: Vec<usize>,
    lengths: Vec<usize>,
    version: bool,
    help: bool,
    fix_imports_only: bool,
    stdin: bool,
    dry_run: bool,
    set_exit_if_changed: bool,
    assume_filename: Option<String>,
}

fn usage_error(msg: Option<&str>) -> String {
    let mut s = String::new();
    if let Some(m) = msg {
        s.push_str(m);
        s.push('\n');
    }
    s.push_str(USAGE);
    s.push_str(VERSION);
    s.push_str("https://github.com/google/google-java-format");
    s
}

fn expand_params_files(args: &[String], out: &mut Vec<String>) -> Result<(), String> {
    for a in args {
        if a.is_empty() {
            continue;
        }
        if let Some(rest) = a.strip_prefix("@@") {
            out.push(format!("@{rest}"));
        } else if let Some(path) = a.strip_prefix('@') {
            let content = std::fs::read_to_string(path)
                .map_err(|e| format!("{path}: could not read file: {e}"))?;
            let parts: Vec<String> = content.split_whitespace().map(str::to_string).collect();
            expand_params_files(&parts, out)?;
        } else {
            out.push(a.clone());
        }
    }
    Ok(())
}

fn parse_args(args: &[String], options: &mut Options) -> Result<Params, String> {
    let mut expanded = Vec::new();
    expand_params_files(args, &mut expanded)?;
    let mut p = Params::default();
    let mut it = expanded.into_iter();
    while let Some(option) = it.next() {
        if !option.starts_with('-') {
            p.files.push(option);
            p.files.extend(it.by_ref());
            break;
        }
        let (flag, value) = match option.find('=') {
            Some(i) => (option[..i].to_string(), Some(option[i + 1..].to_string())),
            None => (option.clone(), None),
        };
        let mut get_value = |value: Option<String>| -> Result<String, String> {
            match value {
                Some(v) => Ok(v),
                None => it
                    .next()
                    .ok_or_else(|| format!("required value was not provided for: {flag}")),
            }
        };
        let parse_int = |v: String, flag: &str| -> Result<usize, String> {
            v.parse::<usize>()
                .map_err(|_| format!("invalid integer value for {flag}: {v}"))
        };
        match flag.as_str() {
            "-i" | "-r" | "-replace" | "--replace" => p.in_place = true,
            "--lines" | "-lines" | "--line" | "-line" => {
                let v = get_value(value)?;
                for r in v.split(',') {
                    let parts: Vec<&str> = r.split(':').collect();
                    let n = |s: &str| {
                        s.trim()
                            .parse::<i64>()
                            .map_err(|_| format!("For input string: \"{s}\""))
                    };
                    match parts.len() {
                        1 => {
                            let l = n(parts[0])? - 1;
                            p.lines.push((l.max(0) as usize, (l + 1).max(0) as usize));
                        }
                        2 => {
                            let a = n(parts[0])? - 1;
                            let b = n(parts[1])? - 1;
                            p.lines.push((a.max(0) as usize, (b + 1).max(0) as usize));
                        }
                        _ => return Err(r.to_string()),
                    }
                }
            }
            "--offset" | "-offset" => {
                let v = get_value(value)?;
                p.offsets.push(parse_int(v, &flag)?);
            }
            "--length" | "-length" => {
                let v = get_value(value)?;
                p.lengths.push(parse_int(v, &flag)?);
            }
            "--google-style" | "-google-style" => options.style = Style::Google,
            "--aosp" | "-aosp" | "-a" => options.style = Style::Aosp,
            "--style" => match get_value(value)?.as_str() {
                "google" => options.style = Style::Google,
                "aosp" => options.style = Style::Aosp,
                s => return Err(format!("invalid style value: {s}")),
            },
            "--version" | "-version" | "-v" => p.version = true,
            "--help" | "-help" | "-h" => p.help = true,
            "--fix-imports-only" => p.fix_imports_only = true,
            "--skip-sorting-imports" => options.sort_imports = false,
            "--skip-removing-unused-imports" => options.remove_unused_imports = false,
            "--skip-reflowing-long-strings" => options.reflow_long_strings = false,
            "--skip-javadoc-formatting" => options.format_javadoc = false,
            "--skip-reordering-modifiers" => options.reorder_modifiers = false,
            "--cleanup" => match value.as_deref() {
                None | Some("true") => options.cleanup = true,
                Some("false") => options.cleanup = false,
                Some(v) => return Err(format!("unexpected --cleanup value: {v}")),
            },
            "--max-line-length" => {
                let n = parse_int(get_value(value)?, &flag)?;
                if n == 0 || n > 999 {
                    return Err(format!(
                        "invalid max-line-length: {n} (must be between 1 and 999)"
                    ));
                }
                options.max_line_length = n;
            }
            "-" => p.stdin = true,
            "-n" | "--dry-run" => p.dry_run = true,
            "--set-exit-if-changed" => p.set_exit_if_changed = true,
            "-assume-filename" | "--assume-filename" => p.assume_filename = Some(get_value(value)?),
            _ => return Err(format!("unexpected flag: {flag}")),
        }
    }
    let files_to_format = p.files.len() + p.stdin as usize;
    let is_selection = !p.lines.is_empty() || !p.offsets.is_empty() || !p.lengths.is_empty();
    if p.in_place && p.files.is_empty() {
        return Err("in-place formatting was requested but no files were provided".into());
    }
    if is_selection && files_to_format != 1 {
        return Err("partial formatting is only support for a single file".into());
    }
    if p.offsets.len() != p.lengths.len() {
        return Err("-offsets and -lengths flags must be provided in matching pairs".into());
    }
    if files_to_format == 0 && !p.version && !p.help {
        return Err("no files were provided".into());
    }
    if p.stdin && !p.files.is_empty() {
        return Err("cannot format from standard input and files simultaneously".into());
    }
    if p.assume_filename.is_some() && !p.stdin {
        return Err("--assume-filename is only supported when formatting standard input".into());
    }
    if p.dry_run && p.in_place {
        return Err("cannot use --dry-run and --replace at the same time".into());
    }
    Ok(p)
}

/// FormatFileCallable.characterRanges.
fn character_ranges(p: &Params, input: &str) -> Vec<CharRange> {
    if p.lines.is_empty() && p.offsets.is_empty() {
        return vec![(0, input.len())];
    }
    let mut ranges = Vec::new();
    // Formatter.lineRangesToCharRanges
    let mut lines = text::line_offsets(input);
    lines.push(input.len() + 1);
    let n = lines.len() - 1;
    for &(a, b) in &p.lines {
        let (a, b) = (a.min(n), b.min(n));
        if a >= b {
            continue;
        }
        let start = lines[a];
        let end = lines[b] - 1;
        if start <= end {
            ranges.push((start.min(input.len()), end.min(input.len())));
        }
    }
    for (i, &off) in p.offsets.iter().enumerate() {
        let len = if p.lengths[i] == 0 { 1 } else { p.lengths[i] };
        let s = text::byte_index(input, off);
        let e = utf16_to_byte_unclamped(input, off + len);
        ranges.push((s, e));
    }
    ranges
}

fn utf16_to_byte_unclamped(input: &str, idx: usize) -> usize {
    let total = text::jlen(input);
    if idx > total {
        input.len() + (idx - total)
    } else {
        text::byte_index(input, idx)
    }
}

fn format_one(p: &Params, options: &Options, input: &str) -> Result<String, FormatError> {
    if p.fix_imports_only {
        return javafmt::fix_imports(input, options);
    }
    javafmt::format_ranges(input, &character_ranges(p, input), options)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = Options::default();
    let p = match parse_args(&args, &mut options) {
        Ok(p) => p,
        Err(msg) => {
            eprint!("{}", usage_error(Some(&msg)));
            return ExitCode::from(2);
        }
    };
    if p.version {
        eprintln!("{VERSION}");
        return ExitCode::SUCCESS;
    }
    if p.help {
        eprint!("{}", usage_error(None));
        return ExitCode::from(2);
    }
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut err = std::io::stderr().lock();
    let ok = if p.stdin {
        let mut buf = Vec::new();
        if std::io::stdin().read_to_end(&mut buf).is_err() {
            return ExitCode::from(1);
        }
        let input = String::from_utf8_lossy(&buf).into_owned();
        let name = p
            .assume_filename
            .clone()
            .unwrap_or_else(|| "<stdin>".into());
        match format_one(&p, &options, &input) {
            Err(e) => {
                let _ = write!(err, "{}", e.format_diagnostic(&name, &input));
                false
            }
            Ok(output) => {
                let changed = output != input;
                if p.dry_run {
                    if changed {
                        let _ = writeln!(out, "{name}");
                    }
                } else {
                    let _ = out.write_all(output.as_bytes());
                }
                !(changed && p.set_exit_if_changed)
            }
        }
    } else {
        format_files(&p, &options, &mut out, &mut err)
    };
    let _ = out.flush();
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

struct FileResult {
    path: PathBuf,
    input: String,
    output: Result<String, FormatError>,
}

fn format_files(p: &Params, options: &Options, out: &mut impl Write, err: &mut impl Write) -> bool {
    let mut all_ok = true;
    let mut jobs: Vec<(PathBuf, String)> = Vec::new();
    for f in &p.files {
        if !f.ends_with(".java") {
            let _ = writeln!(err, "Skipping non-Java file: {f}");
            continue;
        }
        match std::fs::read(f) {
            Ok(bytes) => jobs.push((
                PathBuf::from(f),
                String::from_utf8_lossy(&bytes).into_owned(),
            )),
            Err(e) => {
                let _ = writeln!(err, "{f}: could not read file: {e}");
                all_ok = false;
            }
        }
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(jobs.len())
        .max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<FileResult>>> =
        jobs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= jobs.len() {
                        break;
                    }
                    let (path, input) = &jobs[i];
                    let output = format_one(p, options, input);
                    *results[i].lock().unwrap() = Some(FileResult {
                        path: path.clone(),
                        input: input.clone(),
                        output,
                    });
                }
            });
        }
    });
    let mut results: Vec<FileResult> = results
        .into_iter()
        .map(|m| m.into_inner().unwrap().unwrap())
        .collect();
    results.sort_by(|a, b| a.path.cmp(&b.path));
    for r in results {
        let path_str = r.path.display().to_string();
        let output = match r.output {
            Err(e) => {
                let _ = write!(err, "{}", e.format_diagnostic(&path_str, &r.input));
                all_ok = false;
                continue;
            }
            Ok(o) => o,
        };
        let changed = output != r.input;
        if changed && p.set_exit_if_changed {
            all_ok = false;
        }
        if p.in_place {
            if !changed {
                continue;
            }
            if let Err(e) = std::fs::write(Path::new(&r.path), output.as_bytes()) {
                let _ = writeln!(err, "{path_str}: could not write file: {e}");
                all_ok = false;
            }
        } else if p.dry_run {
            if changed {
                let _ = writeln!(out, "{path_str}");
            }
        } else {
            let _ = out.write_all(output.as_bytes());
        }
    }
    all_ok
}
