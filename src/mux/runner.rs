//! Ejecución de ffmpeg en segundo plano con informe de progreso.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use anyhow::{Context, Result};

use super::FfmpegJob;
use crate::tools::Tool;
use crate::i18n::{t, tf};

pub enum JobEvent {
    /// Fracción completada (0..=1).
    Progress(f32),
    /// Línea de aviso o error de ffmpeg.
    Log(String),
    /// Fin del trabajo; `Err` lleva el motivo.
    Finished(Result<(), String>),
}

pub struct RunningJob {
    child: Arc<Mutex<Child>>,
    cancelled: Arc<AtomicBool>,
}

impl RunningJob {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = lock(&self.child).kill();
    }

    pub fn was_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Lanza ffmpeg. `on_event` se llama desde hilos secundarios.
pub fn spawn(
    job: &FfmpegJob,
    on_event: impl Fn(JobEvent) + Send + Sync + 'static,
) -> Result<RunningJob> {
    let mut command = Tool::Ffmpeg.command()?;
    for (path, contents) in &job.files {
        std::fs::write(path, contents)
            .with_context(|| tf("No se pudo escribir {0}", &[&path.display()]))?;
    }
    let temp_files: Vec<_> = job.files.iter().map(|(path, _)| path.clone()).collect();
    let cleanup = move || {
        for path in &temp_files {
            let _ = std::fs::remove_file(path);
        }
    };
    let spawned = command
        .args(&job.args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context(t("No se pudo iniciar ffmpeg"));
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            cleanup();
            return Err(err);
        }
    };
    let stdout = child.stdout.take().context("ffmpeg sin stdout")?;
    let stderr = child.stderr.take().context("ffmpeg sin stderr")?;
    let child = Arc::new(Mutex::new(child));
    let cancelled = Arc::new(AtomicBool::new(false));
    let on_event = Arc::new(on_event);
    let duration = job.duration.filter(|d| *d > 0.0);

    // stderr: avisos y errores. Se guarda la última línea para el mensaje de error.
    let stderr_reader = {
        let on_event = Arc::clone(&on_event);
        thread::spawn(move || {
            let mut last = None;
            for_each_line(stderr, |line| {
                if !line.is_empty() {
                    last = Some(line.clone());
                    on_event(JobEvent::Log(line));
                }
            });
            last
        })
    };

    // stdout: bloques `clave=valor` de `-progress`. Cuando se cierra, ffmpeg ha terminado.
    {
        let (child, cancelled) = (Arc::clone(&child), Arc::clone(&cancelled));
        thread::spawn(move || {
            for_each_line(stdout, |line| {
                if line == "progress=end" {
                    on_event(JobEvent::Progress(1.0));
                } else if let Some(value) = line.strip_prefix("out_time_us=")
                    && let (Ok(us), Some(total)) = (value.parse::<f64>(), duration)
                {
                    on_event(JobEvent::Progress((us / 1e6 / total).clamp(0.0, 1.0) as f32));
                }
            });
            let last_line = stderr_reader.join().ok().flatten();
            let status = lock(&child).wait();
            cleanup();
            let result = if cancelled.load(Ordering::SeqCst) {
                Err(t("Cancelado por el usuario.").to_string())
            } else {
                match status {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(match last_line {
                        Some(line) => tf("ffmpeg terminó con error ({0}): {1}", &[&status, &line]),
                        None => tf("ffmpeg terminó con error ({0}).", &[&status]),
                    }),
                    Err(err) => Err(tf("Error esperando a ffmpeg: {0}", &[&err])),
                }
            };
            on_event(JobEvent::Finished(result));
        });
    }

    Ok(RunningJob { child, cancelled })
}

fn lock(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
    child.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lee líneas tolerando texto que no sea UTF-8 (hay que vaciar la tubería sí o sí,
/// o ffmpeg se bloquearía al llenarse).
fn for_each_line(reader: impl Read, mut on_line: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => on_line(String::from_utf8_lossy(&buffer).trim_end().to_string()),
        }
    }
}
