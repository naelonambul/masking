use Error::{Runtime, Usage};
use masking::{
    Entity,
    config::Config,
    detector::Region,
    format::{DocumentFormat, TextEncoding},
    pipeline,
};
use serde_json::json;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const HELP: &str = "Usage:
  masking mask <input> [options]       Write <stem>.masked.<ext> beside input
  masking extract <input> [options]    Write unmasked UTF-8 text to stdout by default
  masking formats [--json]             List formats and encodings
  masking regions [--json]             List regions and global detectors
  masking -h, --help | -V, --version

File options:
  -o, --output <path>   Write to a file
  --stdout              Write document only (excludes -o and --json)
  --overwrite           Allow replacing an existing file
  --json                Print metadata only (extract requires -o)
  --encoding <enc>      auto (default), utf-8, cp949, shift_jis, gb18030, windows-1252, windows-1256

Mask options:
  --regions <csv>       Region codes, all or none (default MASKING_REGIONS or KR)
  --spans <path>        Read contextual entities from JSON (4 MiB maximum)
  --spans-stdin         Read the same JSON from stdin instead of --spans
  Example: {\"spans\":[{\"text\":\"Alice\",\"category\":\"PERSON\"}]}";

pub enum Error {
    Usage(&'static str),
    Runtime(String),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Runtime(format!("I/O error: {}", e.kind()))
    }
}

fn list(command: &str, json: bool) -> Result<(), Error> {
    let mut out = io::stdout().lock();
    if command == "regions" {
        let regions: Vec<_> = Region::ALL.iter().map(Region::code).collect();
        let global = ["EMAIL", "CARD"];
        if json {
            writeln!(
                out,
                "{}",
                json!({"regions":regions,"global_detectors":global})
            )?;
        } else {
            writeln!(
                out,
                "Regions: {}\nAlways on: {}",
                regions.join(", "),
                global.join(", ")
            )?;
        }
    } else {
        use DocumentFormat::*;
        let formats = [
            PlainText, Markdown, Csv, Tsv, Json, Xml, Yaml, Docx, Hwpx, Odt, Xlsx, Ods, Pptx, Odp,
            Eml, Ofd, Pdf,
        ];
        let encodings = [
            "auto",
            "utf-8",
            "cp949",
            "shift_jis",
            "gb18030",
            "windows-1252",
            "windows-1256",
        ];
        let mut catalog = json!({"formats":{},"encodings":encodings});
        if !json {
            writeln!(out, "formats (input -> output)")?;
        }
        for format in formats {
            let label = json!(format);
            let name = label.as_str().unwrap();
            let ext = format.output().extension();
            catalog["formats"][name] = json!(ext);
            if !json {
                writeln!(out, "  {name} -> {ext}")?;
            }
        }
        if json {
            writeln!(out, "{catalog}")?;
        } else {
            writeln!(out, "Encodings: {}", encodings.join(", "))?;
        }
    }
    Ok(())
}

fn read_spans(reader: impl Read) -> Result<Vec<Entity>, Error> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    #[derive(serde::Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Input {
        Document { spans: Vec<Entity> },
        Array(Vec<Entity>),
    }
    let mut data = Vec::new();
    reader.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(Runtime("Spans exceed 4 MiB".into()));
    }
    match serde_json::from_slice(&data).map_err(|_| Runtime("Invalid spans JSON".into()))? {
        Input::Document { spans } | Input::Array(spans) => Ok(spans),
    }
}

pub fn run() -> Result<(), Error> {
    let mut args = std::env::args_os().skip(1).map(|s| {
        s.into_string()
            .map_err(|_| Usage("Expected UTF-8 arguments"))
    });
    let command = args.next().ok_or(Usage("Missing command"))??;
    let mask = match command.as_str() {
        "-h" | "--help" => return Ok(writeln!(io::stdout(), "{HELP}")?),
        "-V" | "--version" => {
            return Ok(writeln!(
                io::stdout(),
                "masking {}",
                env!("CARGO_PKG_VERSION")
            )?);
        }
        "formats" | "regions" => {
            let json = match args.next().transpose()?.as_deref() {
                None => false,
                Some("--json") if args.next().is_none() => true,
                _ => return Err(Usage("Expected only optional --json")),
            };
            return list(&command, json);
        }
        "mask" => true,
        "extract" => false,
        _ => return Err(Usage("Unknown command")),
    };
    let mut input = None;
    let mut output = None;
    let mut stdout = false;
    let mut overwrite = false;
    let mut summary = false;
    let mut encoding = None;
    let mut regions = None;
    let mut spans = None;
    let mut spans_stdin = false;
    while let Some(arg) = args.next() {
        let arg = arg?;
        let mut value = || {
            args.next()
                .transpose()?
                .filter(|v| !v.starts_with('-') && !v.trim().is_empty())
                .ok_or(Usage("Missing option value"))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(writeln!(io::stdout(), "{HELP}")?),
            "--stdout" => {
                stdout = true;
            }
            "--overwrite" => {
                overwrite = true;
            }
            "--json" => {
                summary = true;
            }
            "-o" | "--output" if output.is_none() => {
                output = Some(PathBuf::from(value()?));
            }
            "--encoding" => {
                encoding = TextEncoding::parse(&value()?).map_err(|_| Usage("Invalid encoding"))?;
            }
            "--regions" if mask => {
                regions =
                    Some(Region::parse_list(&value()?).map_err(|_| Usage("Invalid regions"))?);
            }
            "--spans" if mask && spans.is_none() => spans = Some(value()?),
            "--spans-stdin" if mask => spans_stdin = true,
            path if !path.starts_with('-') && input.is_none() => {
                input = Some(PathBuf::from(path));
            }
            _ => return Err(Usage("Unexpected argument")),
        };
    }
    let input = input.ok_or(Usage("Missing input"))?;
    if stdout && (output.is_some() || summary) {
        return Err(Usage("--stdout conflicts with --output and --json"));
    }
    if !mask && summary && output.is_none() {
        return Err(Usage("extract --json requires -o <path>"));
    }
    if spans_stdin && spans.is_some() {
        return Err(Usage("--spans conflicts with --spans-stdin"));
    }
    let mut config = Config::from_env_with_regions(regions).map_err(|e| Runtime(e.to_string()))?;
    config.pdf_worker_bin = Some(std::env::current_exe()?);
    let mut bytes = Vec::new();
    File::open(&input)?
        .take((config.max_input_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    let name = input
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(Usage("Expected a file"))?;
    let doc = pipeline::extract(&config, name, bytes, encoding).map_err(Runtime)?;
    let format = doc.format;
    let encoding = doc.encoding;
    if mask && !stdout && output.is_none() {
        let mut stem = input
            .file_stem()
            .ok_or(Usage("Missing file stem"))?
            .to_owned();
        stem.push(format!(".masked.{}", format.output().extension()));
        output = Some(input.with_file_name(stem));
    }
    if let Some(path) = &output
        && path.try_exists()?
    {
        if !overwrite {
            return Err(Runtime(EXISTS.into()));
        }
        let destination = path.canonicalize()?;
        let spans_path = spans.as_ref().map(std::fs::canonicalize).transpose()?;
        if input.canonicalize()? == destination || spans_path.as_ref() == Some(&destination) {
            return Err(Runtime("Input and output must be different files".into()));
        }
    }
    let result = if mask {
        let entities = if let Some(path) = spans {
            read_spans(File::open(path)?)?
        } else if spans_stdin {
            read_spans(io::stdin().lock())?
        } else {
            Vec::new()
        };
        pipeline::mask(&config, doc, &entities).map_err(Runtime)?
    } else {
        pipeline::Masked {
            text: doc.text,
            counts: Default::default(),
        }
    };
    if let Some(path) = output {
        write_output(&path, result.text.as_bytes(), overwrite)?;
        if summary {
            let report = json!({
                "input_format": format,
                "output_format": format.output(),
                "encoding": encoding,
                "output_path": path,
                "counts": result.counts,
                "total_masked": result.counts.values().sum::<usize>(),
            });
            writeln!(io::stdout(), "{report}")?;
        }
    } else {
        io::stdout().lock().write_all(result.text.as_bytes())?;
    }
    Ok(())
}

const EXISTS: &str = "Output already exists. Use --overwrite to replace it.";

fn write_output(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), Error> {
    // Stage replacements in the same directory so rename never truncates a symlink target.
    let staged = path.with_file_name(format!(".masking-{}.tmp", std::process::id()));
    let target = if overwrite { staged.as_path() } else { path };
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(target).map_err(|e| {
        if !overwrite && e.kind() == io::ErrorKind::AlreadyExists {
            Runtime(EXISTS.into())
        } else {
            e.into()
        }
    })?;
    let result = file.write_all(bytes);
    drop(file);
    let result = result.and_then(|()| {
        if overwrite {
            std::fs::rename(target, path)
        } else {
            Ok(())
        }
    });
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    Ok(result?)
}
