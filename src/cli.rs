use Error::{Runtime, Usage};
use masking::{
    config::{Config, LlmApiMode},
    detector::Region,
    format::{DocumentFormat, TextEncoding},
    pipeline,
};
use serde_json::json;
use std::{
    collections::HashMap,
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
  --ocr                 Enable local OCR
  --ocr-base-url <url>  Set OCR service URL

Mask options:
  --regions <csv>       Region codes, all or none (default MASKING_REGIONS or KR)
  --model <id>          Override LLM_MODEL
  --base-url <url>      Override LLM_BASE_URL
  --api-mode <mode>     chat or responses
  --allow-remote-llm    Permit a remote model without OCR
  --allow-container-net Permit container service names

Set LLM_API_KEY or LLM_API_KEY_FILE in the environment.";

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
        let mut catalog = json!({"formats":{},"ocr_formats":{},"encodings":encodings});
        for (key, items) in [
            ("formats", formats.as_slice()),
            ("ocr_formats", &[Png, Jpeg, Webp][..]),
        ] {
            if !json {
                writeln!(out, "{key} (input -> output)")?;
            }
            for &format in items {
                let label = json!(format);
                let name = label.as_str().unwrap();
                let ext = format.output().extension();
                catalog[key][name] = json!(ext);
                if !json {
                    writeln!(out, "  {name} -> {ext}")?;
                }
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
    let mut settings = HashMap::new();
    while let Some(arg) = args.next() {
        let arg = arg?;
        let mut value = || {
            args.next()
                .transpose()?
                .filter(|v| !v.starts_with('-') && !v.trim().is_empty())
                .ok_or(Usage("Missing option value"))
        };
        let (key, val) = match arg.as_str() {
            "-h" | "--help" => return Ok(writeln!(io::stdout(), "{HELP}")?),
            "--stdout" => {
                stdout = true;
                continue;
            }
            "--overwrite" => {
                overwrite = true;
                continue;
            }
            "--json" => {
                summary = true;
                continue;
            }
            "-o" | "--output" if output.is_none() => {
                output = Some(PathBuf::from(value()?));
                continue;
            }
            "--encoding" => {
                encoding = TextEncoding::parse(&value()?).map_err(|_| Usage("Invalid encoding"))?;
                continue;
            }
            "--ocr" => ("OCR_ENABLED", "true".into()),
            "--ocr-base-url" => ("OCR_BASE_URL", value()?),
            "--regions" if mask => {
                let csv = value()?;
                Region::parse_list(&csv).map_err(|_| Usage("Invalid regions"))?;
                ("MASKING_REGIONS", csv)
            }
            "--api-mode" if mask => {
                let mode = value()?;
                mode.parse::<LlmApiMode>()
                    .map_err(|_| Usage("Expected chat or responses"))?;
                ("LLM_API_MODE", mode)
            }
            "--model" if mask => ("LLM_MODEL", value()?),
            "--base-url" if mask => ("LLM_BASE_URL", value()?),
            "--allow-remote-llm" if mask => ("ALLOW_REMOTE_LLM", "true".into()),
            "--allow-container-net" if mask => ("ALLOW_CONTAINER_NET", "true".into()),
            path if !path.starts_with('-') && input.is_none() => {
                input = Some(PathBuf::from(path));
                continue;
            }
            _ => return Err(Usage("Unexpected argument")),
        };
        settings.insert(key, val);
    }
    let input = input.ok_or(Usage("Missing input"))?;
    if stdout && (output.is_some() || summary) {
        return Err(Usage("--stdout conflicts with --output and --json"));
    }
    if !mask && summary && output.is_none() {
        return Err(Usage("extract --json requires -o <path>"));
    }
    let mut config = Config::from_env_with(mask, &settings).map_err(|e| Runtime(e.to_string()))?;
    config.pdf_worker_bin = Some(std::env::current_exe()?);
    let mut bytes = Vec::new();
    File::open(&input)?
        .take((config.max_input_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let name = input
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(Usage("Expected a file"))?;
    let doc = runtime
        .block_on(pipeline::extract(&config, name, bytes, encoding))
        .map_err(Runtime)?;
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
        if input.canonicalize()? == path.canonicalize()? {
            return Err(Runtime("Input and output must be different files".into()));
        }
    }
    let result = if mask {
        runtime
            .block_on(pipeline::mask(&config, doc))
            .map_err(Runtime)?
    } else {
        pipeline::Masked {
            text: doc.text,
            counts: Default::default(),
            chunks: 0,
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
                "chunks": result.chunks,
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
