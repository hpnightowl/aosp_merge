use colored::*;
use std::process;
use std::{error::Error, fmt};

pub type DynError = Box<dyn std::error::Error>;

fn log(kind: ColoredString, message: &str) {
    println!("{}: {}", kind, message);
}

pub fn log_err(message: &str) {
    log("ERR".red(), message);
}

pub fn log_warn(message: &str) {
    log("WARN".yellow(), message);
}

#[derive(Debug)]
pub struct AmError {
    pub severity: Severity,
    pub message: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Severity {
    Insignificant,
    Warning,
    Fatal,
}

impl Error for AmError {}

impl fmt::Display for AmError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub fn handle_err(err: &DynError) {
    match err.downcast_ref::<AmError>() {
        Some(am_error) => match am_error.severity {
            Severity::Insignificant => {}
            Severity::Warning => log_warn(am_error.message.as_str()),
            Severity::Fatal => {
                log_err(am_error.message.as_str());
                process::exit(1);
            }
        },
        None => log_err(format!("{}", err).as_str()),
    }
}
