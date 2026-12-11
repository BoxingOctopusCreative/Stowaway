//! The control socket the CLI talks to. One JSON command per line in, one
//! JSON response per line out. Commands are handed to the main thread.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{channel, Receiver, Sender};
use stowaway_core::automation::{Command, Response};
use stowaway_core::config::socket_path;

pub type Request = (Command, Sender<Response>);

pub fn start() -> Receiver<Request> {
    let (tx, rx) = channel::<Request>();
    let path = socket_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => {
            // Only this user may talk to it.
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        let mut writer = match stream.try_clone() {
                            Ok(w) => w,
                            Err(_) => return,
                        };
                        for line in BufReader::new(stream).lines().map_while(Result::ok) {
                            let resp = match serde_json::from_str::<Command>(&line) {
                                Err(e) => Response::err(format!("bad command: {e}")),
                                Ok(cmd) => {
                                    let (rtx, rrx) = channel();
                                    if tx.send((cmd, rtx)).is_err() {
                                        return;
                                    }
                                    rrx.recv()
                                        .unwrap_or_else(|_| Response::err("app is shutting down"))
                                }
                            };
                            let mut s = serde_json::to_string(&resp).unwrap_or_default();
                            s.push('\n');
                            if writer.write_all(s.as_bytes()).is_err() {
                                return;
                            }
                        }
                    });
                }
            });
        }
        Err(e) => crate::logf!("control socket unavailable at {}: {e}", path.display()),
    }
    rx
}
