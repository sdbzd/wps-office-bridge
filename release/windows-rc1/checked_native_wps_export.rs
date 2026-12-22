use std::{error::Error, ffi::OsStr, fs, io::{Read, Write}, path::Path};

fn export(input: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    if !output.extension().and_then(OsStr::to_str).is_some_and(|s| s.eq_ignore_ascii_case("docx")) {
        return Err("output must have a .docx extension".into());
    }
    const MAX_INPUT: u64 = 128 * 1024 * 1024;
    let file = fs::File::open(input)?;
    if !file.metadata()?.is_file() { return Err("input must be a regular file".into()); }
    let mut bytes = Vec::new();
    file.take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT { return Err("input exceeds 128 MiB".into()); }
    let shared = craft_doc_binary::read_checked_native_wps_for_docx(&bytes)?;
    let result = craft_docx::write(&shared)?;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(output)?;
    file.write_all(&result)?;
    file.sync_all()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output] = args.as_slice() else {
        return Err("usage: checked_native_wps_export <source> <new.docx>".into());
    };
    export(Path::new(input), Path::new(output))
}
