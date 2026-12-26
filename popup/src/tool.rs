use serde_json::Value;
use solanum_common::look::Row;
use solanum_common::run::Limit;
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::later;
use crate::find::say;

const ASKING: u64 = 10;
const JOINING: u64 = 120;

pub fn said(output: &solanum_common::run::Output, program: &str) -> String {
    let errors = output.errors();
    let last = errors.lines().rev().find(|line| !line.trim().is_empty());
    let last = last.map(|line| {
        line.trim()
            .trim_start_matches(program)
            .trim_start_matches(": ")
    });
    last.filter(|line| !line.is_empty())
        .map_or_else(|| t("%s didn't work", &[&program]), str::to_string)
}

pub fn json(program: &str, args: &[&str]) -> Result<Value, String> {
    json_within(ASKING, program, args)
}

pub fn json_within(seconds: u64, program: &str, args: &[&str]) -> Result<Value, String> {
    let output = Limit::secs(seconds)
        .capture(program, args)
        .map_err(|error| t("%s didn't start: %s", &[&program, &error]))?;
    match serde_json::from_slice(&output.stdout) {
        Ok(value) => Ok(value),
        Err(_) => Err(said(&output, program)),
    }
}

pub fn run(program: &str, args: &[String], input: Option<String>) -> Result<(), String> {
    let mut limit = Limit::secs(if input.is_some() { JOINING } else { ASKING });
    if let Some(input) = input {
        limit = limit.feed(input + "\n");
    }
    let output = limit
        .capture(program, args)
        .map_err(|error| t("%s didn't start: %s", &[&program, &error]))?;
    match output.ok() {
        true => Ok(()),
        false if output.timed_out => Err(t("It took too long", &[])),
        false => Err(said(&output, program)),
    }
}

pub fn keep(row: &Row, help: &str, program: &'static str, args: Vec<String>) {
    let (row, help) = (row.clone(), help.to_string());
    later(
        move || run(program, &args, None),
        move |done| {
            let failed = done.as_ref().err();
            say(&row, failed.map(|_| Status::Fail), failed.unwrap_or(&help));
        },
    );
}

pub fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}
