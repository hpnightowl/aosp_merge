use crate::utils::{AmError, DynError, Severity};
use quick_xml::{events::Event, Reader};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

pub struct MergeItem {
    pub fs_path: String,   // local path, e.g. "bionic"
    pub aosp_path: String, // AOSP project name, e.g. "platform/bionic"
}

pub fn parse_aosp_fetch_url(base_xmlp: &str) -> Result<String, DynError> {
    let xml_path = Path::new(base_xmlp);

    if !xml_path.exists() {
        return Err(Box::new(AmError {
            severity: Severity::Fatal,
            message: format!("cannot access base manifest '{}': no such file", base_xmlp),
        }));
    }

    let mut reader: Reader<BufReader<File>> = match Reader::from_file(xml_path) {
        Ok(r) => r,
        Err(e) => {
            return Err(Box::new(AmError {
                severity: Severity::Fatal,
                message: format!("failed to open base manifest: {}", e),
            }));
        }
    };

    reader.trim_text(true);

    let mut buf: Vec<u8> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) if e.name().as_ref() == b"remote" => {
                let mut is_aosp = false;
                let mut fetch: Option<String> = None;

                for attr_r in e.attributes() {
                    let attr = attr_r?;
                    match attr.key.as_ref() {
                        b"name" => {
                            if attr.value.as_ref() == b"aosp" {
                                is_aosp = true;
                            }
                        }
                        b"fetch" => {
                            fetch = Some(String::from_utf8(attr.value.to_vec())?);
                        }
                        _ => {}
                    }
                }

                if is_aosp {
                    if let Some(url) = fetch {
                        return Ok(if url.ends_with('/') {
                            url
                        } else {
                            url + "/"
                        });
                    }
                }
            }

            Ok(Event::Eof) => break,

            Err(e) => {
                return Err(Box::new(AmError {
                    severity: Severity::Fatal,
                    message: format!("error parsing base manifest: {}", e),
                }));
            }

            _ => {}
        }

        buf.clear();
    }

    // Fallback if remote name="aosp" not found
    Ok("https://android.googlesource.com/".to_string())
}

pub fn parse_fork_manifest(xmlp: &str, target_remote: &str) -> Result<Vec<MergeItem>, DynError> {
    let xml_path = Path::new(xmlp);

    if !xml_path.exists() {
        return Err(Box::new(AmError {
            severity: Severity::Fatal,
            message: format!("cannot access manifest '{}': no such file", xmlp),
        }));
    }

    if xml_path.is_dir() {
        return Err(Box::new(AmError {
            severity: Severity::Fatal,
            message: format!("'{}' is a directory, not a manifest file", xmlp),
        }));
    }

    let mut reader: Reader<BufReader<File>> = match Reader::from_file(xml_path) {
        Ok(r) => r,
        Err(e) => {
            return Err(Box::new(AmError {
                severity: Severity::Fatal,
                message: format!("failed to open manifest: {}", e),
            }));
        }
    };

    reader.trim_text(true);

    let mut buf: Vec<u8> = Vec::new();
    let mut items: Vec<MergeItem> = Vec::new();
    let mut pending_aosp: Option<String> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"remove-project" => {
                    for attr_r in e.attributes() {
                        let attr = attr_r?;
                        if attr.key.as_ref() == b"name" {
                            pending_aosp = Some(String::from_utf8(attr.value.to_vec())?);
                            break;
                        }
                    }
                }

                b"project" => {
                    let mut fs_path: Option<String> = None;
                    let mut remote: Option<String> = None;

                    for attr_r in e.attributes() {
                        let attr = attr_r?;
                        match attr.key.as_ref() {
                            b"path" => {
                                fs_path = Some(String::from_utf8(attr.value.to_vec())?);
                            }
                            b"remote" => {
                                remote = Some(String::from_utf8(attr.value.to_vec())?);
                            }
                            _ => {}
                        }
                    }

                    if remote.as_deref() == Some(target_remote) {
                        if let (Some(aosp), Some(path)) = (pending_aosp.take(), fs_path) {
                            items.push(MergeItem {
                                fs_path: path,
                                aosp_path: aosp,
                            });
                        }
                    } else {
                        // Not our target remote — clear pending so it doesn't bleed through
                        pending_aosp = None;
                    }
                }

                _ => {}
            },

            Ok(Event::Start(ref e)) if e.name().as_ref() == b"project" => {
                let mut fs_path: Option<String> = None;
                let mut remote: Option<String> = None;

                for attr_r in e.attributes() {
                    let attr = attr_r?;
                    match attr.key.as_ref() {
                        b"path" => {
                            fs_path = Some(String::from_utf8(attr.value.to_vec())?);
                        }
                        b"remote" => {
                            remote = Some(String::from_utf8(attr.value.to_vec())?);
                        }
                        _ => {}
                    }
                }

                if remote.as_deref() == Some(target_remote) {
                    if let (Some(aosp), Some(path)) = (pending_aosp.take(), fs_path) {
                        items.push(MergeItem {
                            fs_path: path,
                            aosp_path: aosp,
                        });
                    }
                } else {
                    pending_aosp = None;
                }
            }

            Ok(Event::Eof) => break,

            Err(e) => {
                return Err(Box::new(AmError {
                    severity: Severity::Fatal,
                    message: format!("error parsing manifest: {}", e),
                }));
            }

            _ => {}
        }

        buf.clear();
    }

    Ok(items)
}
