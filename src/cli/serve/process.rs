// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic), Spore (@s-cerevisiae)

use camino::Utf8Path;
use eyre::{eyre, WrapErr};

use crate::{
    cli::output::{stderrln, stdout_line},
    environment,
};

use super::server::BuiltinServer;

/// The running HTTP server backing the `serve` command.
pub(super) enum ServeHandle {
    Builtin(BuiltinServer),
    External(std::process::Child),
}

impl ServeHandle {
    /// Stop the server: signal the built-in accept loop, or terminate and reap
    /// the external child process.
    pub fn kill(&mut self) {
        match self {
            ServeHandle::Builtin(server) => server.kill(),
            ServeHandle::External(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// The startup message to print after watch setup. External servers print
    /// their own banner through the relayed output.
    pub fn banner(&self) -> Option<String> {
        match self {
            ServeHandle::Builtin(server) => Some(server.banner()),
            ServeHandle::External(_) => None,
        }
    }
}

fn parse_command(command: &[String], output: &Utf8Path) -> eyre::Result<std::process::Command> {
    let (program, args) = command.split_first().ok_or_else(|| {
        eyre!("`serve.command` must specify an executable for an external server")
    })?;
    let mut serve = std::process::Command::new(program);
    for arg in args {
        if arg == "<output>" {
            serve.arg(output);
            continue;
        }
        serve.arg(arg);
    }
    Ok(serve)
}

fn relay_output<R: std::io::Read + Send + 'static>(stream: R, is_stderr: bool) -> eyre::Result<()> {
    use std::io::{BufRead, BufReader};
    let label = if is_stderr { "stderr" } else { "stdout" };
    std::thread::Builder::new()
        .spawn(move || {
            let mut stdout_failed = false;
            for line in BufReader::new(stream).lines() {
                match line {
                    Ok(line) if is_stderr => stderrln!("<r>[serve] Error: {}</>", line),
                    Ok(line) if !stdout_failed => {
                        if let Err(err) = stdout_line(format_args!("[serve] {line}")) {
                            stderrln!(
                                "<r>[serve] External server output could not be relayed: {:#}</>",
                                err
                            );
                            // Keep draining the pipe so the child can keep serving.
                            stdout_failed = true;
                        }
                    }
                    Ok(_) => {}
                    Err(err) => {
                        stderrln!("<r>[serve] {} read error: {}</>", label, err);
                        break;
                    }
                }
            }
        })
        .wrap_err_with(|| format!("failed to start {label} relay for the external server"))?;
    Ok(())
}

fn spawn_external(command: &[String]) -> eyre::Result<std::process::Child> {
    let output = environment::output_dir();
    let mut command = parse_command(command, &output)?;
    let mut serve = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .wrap_err_with(|| {
            format!(
                "failed to start external server {:?} for `{output}`",
                command.get_program()
            )
        })?;

    let relay_result = (|| -> eyre::Result<()> {
        if let Some(serve_stdout) = serve.stdout.take() {
            relay_output(serve_stdout, false)?;
        }
        if let Some(serve_stderr) = serve.stderr.take() {
            relay_output(serve_stderr, true)?;
        }
        Ok(())
    })();

    if let Err(err) = relay_result {
        let _ = serve.kill();
        let _ = serve.wait();
        return Err(err);
    }

    Ok(serve)
}

pub(super) fn spawn_serve_process() -> eyre::Result<ServeHandle> {
    let command = environment::serve_command();
    let port = environment::serve_port();
    if command.is_empty() {
        Ok(ServeHandle::Builtin(BuiltinServer::spawn(port)?))
    } else if port.is_some() {
        Err(eyre!(
            "`serve.port` only applies to the built-in server; set the port in `serve.command` for an external server"
        ))
    } else {
        Ok(ServeHandle::External(spawn_external(&command)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_command_requires_an_executable() {
        let error = parse_command(&[], Utf8Path::new("public")).unwrap_err();
        assert!(error
            .to_string()
            .contains("`serve.command` must specify an executable"));
    }

    #[test]
    fn external_command_substitutes_output_as_one_argument() {
        let args = ["server".into(), "<output>".into(), "--flag".into()];
        let command = parse_command(&args, Utf8Path::new("public output")).unwrap();
        assert_eq!(command.get_program(), "server");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["public output", "--flag"]
        );
    }
}
