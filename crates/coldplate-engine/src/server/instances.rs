use std::os::fd::AsFd;

use coldplate_ipc::folders::{self, Folders, Held};

use super::*;
use crate::config::Config;

type Answer = Result<Commands, String>;
type Reply = SyncSender<Answer>;

pub(super) fn open(commands: &Commands, serial: String, safe_mode: bool) -> Answer {
    let (reply, ready) = mpsc::sync_channel(1);
    let offline = || tr("The service stopped before the OCTO could be opened.");
    if !commands.send(Command::OpenOcto {
        serial,
        safe_mode,
        reply,
    }) {
        return Err(offline());
    }
    ready.recv().map_err(|_| offline())?
}

struct Worker {
    commands: Commands,
    stop: Arc<AtomicBool>,
    handle: thread::JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct Instances {
    pub(super) own: Option<String>,
    workers: HashMap<String, Worker>,
    pub(super) resume: bool,
    enabled: Option<PathBuf>,
    attempted: std::collections::HashSet<String>,
}

impl Instances {
    pub(super) fn running(&mut self, serial: &str) -> bool {
        self.workers
            .retain(|_, worker| !worker.handle.is_finished());
        self.workers.contains_key(serial)
    }

    pub(super) fn refresh(
        &mut self,
        session: &mut Session,
        nodes: &[hidraw::Found],
    ) -> Option<Event> {
        self.workers
            .retain(|_, worker| !worker.handle.is_finished());
        if self.resume {
            for found in nodes
                .iter()
                .filter(|node| node.product_id == USB_PRODUCT_ID)
            {
                let serial = &found.serial;
                if self.workers.contains_key(serial)
                    || self.attempted.contains(serial)
                    || session.can_open_separately(serial).is_err()
                    || !session
                        .instance_folders(serial)
                        .is_some_and(|folders| folders.root.join("enabled").is_file())
                    || !matches!(Target::find(Some(serial)), Ok(Some(_)))
                {
                    continue;
                }
                self.attempted.insert(serial.clone());
                if let Err(error) = self.start(session, serial.clone(), false, None) {
                    session.note(&error);
                }
            }
        }
        let mut active: Vec<_> = self.workers.keys().cloned().collect();
        active.sort();
        session.show_instances(active)
    }

    pub(super) fn disable(&self) -> Result<(), String> {
        if let Some(path) = &self.enabled {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }

    pub(super) fn attach(
        &mut self,
        session: &Session,
        serial: String,
        safe_mode: bool,
        reply: Reply,
    ) {
        if let Err(message) = self.start(session, serial, safe_mode, Some(&reply)) {
            let _ = reply.send(Err(message));
        }
    }

    fn start(
        &mut self,
        session: &Session,
        serial: String,
        safe_mode: bool,
        reply: Option<&Reply>,
    ) -> Result<(), String> {
        session.can_open_separately(&serial)?;
        if self.running(&serial) {
            if safe_mode {
                return Err(tr("Stop this OCTO before starting it in safe mode."));
            }
            if let Some(reply) = reply {
                let _ = reply.send(Ok(self.workers[&serial].commands.clone()));
            }
            return Ok(());
        }
        if !matches!(Target::find(Some(&serial)), Ok(Some(_))) {
            return Err(tr(
                "Wait for the OCTO list to settle and check the connection again.",
            ));
        }
        let folders = session
            .instance_folders(&serial)
            .ok_or_else(|| tr("Check the OCTO serial number."))?;
        let (commands, inbox) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let owner = serial.clone();
        let sender = commands.clone();
        let answer = reply.cloned();
        let enabled = folders.root.join("enabled");
        let handle = threads::spawn("coldplate-octo", move || {
            let (mut service, _held) = match prepare(folders, owner, safe_mode, worker_stop) {
                Ok(ready) => ready,
                Err(message) => {
                    if let Some(answer) = answer {
                        let _ = answer.send(Err(message));
                    } else {
                        eprintln!("coldplate: {message}");
                    }
                    return;
                }
            };
            if let Some(answer) = answer {
                if let Err(error) = fs::File::create_new(&enabled)
                    && error.kind() != io::ErrorKind::AlreadyExists
                {
                    let _ = answer.send(Err(error.to_string()));
                    return;
                }
                if answer.send(Ok(sender.clone())).is_err() {
                    return;
                }
            }
            service.instances.enabled = Some(enabled);
            service.with_web(sender).run(inbox, Vec::new());
        })
        .map_err(|error| error.to_string())?;
        self.attempted.insert(serial.clone());
        self.workers.insert(
            serial,
            Worker {
                commands,
                stop,
                handle,
            },
        );
        Ok(())
    }

    pub(super) fn sleep(&self, lock: Option<&zbus::zvariant::OwnedFd>) {
        for worker in self.workers.values() {
            let lock = lock
                .and_then(|fd| fd.as_fd().try_clone_to_owned().ok())
                .map(Into::into);
            worker.commands.send(Command::Sleep(Sleep::Going(lock)));
        }
    }

    pub(super) fn wake(&self) {
        for worker in self.workers.values() {
            worker.commands.send(Command::Sleep(Sleep::Woke));
        }
    }

    pub(super) fn stop(&mut self) {
        for worker in self.workers.values() {
            worker.stop.store(true, Ordering::Release);
        }
        for (_, worker) in self.workers.drain() {
            let _ = worker.handle.join();
        }
    }
}

fn prepare(
    folders: Folders,
    serial: String,
    safe_mode: bool,
    stop: Arc<AtomicBool>,
) -> Result<(Service, Held), String> {
    let held = folders
        .hold()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| tr("This OCTO is already in use."))?;
    let path = folders.engine_file();
    let mut config = Config::load_or_default(&path).map_err(|e| e.to_string())?;
    if config
        .service
        .octo
        .as_ref()
        .is_some_and(|old| *old != serial)
    {
        return Err(tr("These settings belong to another OCTO."));
    }
    Config::keep_newer(&path).map_err(|e| e.to_string())?;
    if config.service.octo.is_none() || safe_mode {
        config.service.octo = Some(serial.clone());
        if safe_mode {
            config.service = config.service.in_safe_mode();
            if let Some(mark) = folders::own_mark()
                && let Some(entry) = config.accounts.home_assistant.get_mut(&mark)
            {
                entry.access.control = false;
                entry.access.values = false;
            }
        }
        config.save(&path).map_err(|e| e.to_string())?;
    }
    let mut sensors = crate::host::discover_all_at_start(config.service.monitor);
    crate::session::offered(&mut sensors, &config, &[]);
    let mut session = Session::new(
        config,
        Some(path),
        folders,
        host_sensor_infos(&sensors),
        Box::new(crate::effects::System::default()),
    );
    session.fix_octo(serial.clone())?;
    session.set_mark(folders::own_mark());
    let mut service = Service::new(session, sensors, stop);
    service.instances.own = Some(serial);
    Ok((service, held))
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_ipc::{MOST_EVENT_LINE, write_message};

    const OTHER: &str = "10000-00002";

    fn next(queue: &Inbox) -> Command {
        queue.recv_timeout(Duration::from_secs(3)).unwrap()
    }

    fn client(commands: Commands) -> BufReader<UnixStream> {
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        serve_client(7, server, commands).unwrap();
        write_message(
            &client,
            &Request::OpenOcto {
                serial: OTHER.into(),
                safe_mode: false,
            },
        )
        .unwrap();
        BufReader::new(client)
    }

    fn reply(inbox: &Inbox, answer: Answer) {
        let Command::OpenOcto {
            serial,
            safe_mode,
            reply,
        } = next(inbox)
        else {
            panic!()
        };
        assert_eq!(serial, OTHER);
        assert!(!safe_mode);
        assert!(reply.send(answer).is_ok());
    }

    #[test]
    fn a_socket_keeps_the_selected_queue_even_when_the_primary_is_full() {
        let (primary, main) = channel();
        let (other, second) = channel();
        let mut socket = client(primary.clone());
        reply(&main, Ok(other));
        assert_eq!(
            read_message(&mut socket, MOST_EVENT_LINE).unwrap(),
            Some(Event::Done)
        );
        for _ in 0..COMMAND_QUEUE {
            assert!(primary.normal.try_send(Command::Left { client: 1 }).is_ok());
        }
        write_message(socket.get_ref(), &Request::Subscribe).unwrap();
        let joined = next(&second);
        assert!(matches!(joined, Command::Joined { client: 7, .. }));
        assert!(matches!(
            next(&second),
            Command::Request {
                client: 7,
                request: Request::Subscribe,
                ..
            }
        ));
        write_message(socket.get_ref(), &Request::Quit).unwrap();
        assert!(matches!(
            second.urgent.recv_timeout(Duration::from_secs(3)).unwrap(),
            Command::Quit { client: 7, .. }
        ));
        assert!(main.urgent.try_recv().is_err());
    }

    #[test]
    fn refusal_cannot_send_a_following_request_to_the_primary() {
        let (primary, main) = channel();
        let mut socket = client(primary);
        write_message(socket.get_ref(), &Request::Quit).unwrap();
        reply(&main, Err("offline".into()));
        assert_eq!(
            read_message(&mut socket, MOST_EVENT_LINE).unwrap(),
            Some(Event::Failed {
                message: "offline".into()
            })
        );
        assert!(matches!(
            read_message::<Event>(&mut socket, MOST_EVENT_LINE),
            Ok(None) | Err(_)
        ));
        assert!(main.normal.try_recv().is_err());
        assert!(main.urgent.try_recv().is_err());
    }

    #[test]
    fn an_established_client_cannot_change_queues() {
        let (primary, main) = channel();
        let (a, b) = UnixStream::pair().unwrap();
        serve_client(1, b, primary).unwrap();
        a.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write_message(&a, &Request::Subscribe).unwrap();
        let joined = next(&main);
        assert!(matches!(joined, Command::Joined { .. }));
        assert!(matches!(
            next(&main),
            Command::Request {
                request: Request::Subscribe,
                ..
            }
        ));
        write_message(
            &a,
            &Request::OpenOcto {
                serial: OTHER.into(),
                safe_mode: false,
            },
        )
        .unwrap();
        assert!(matches!(
            read_message::<Event>(&mut BufReader::new(a), MOST_EVENT_LINE).unwrap(),
            Some(Event::Failed { .. })
        ));
        assert!(matches!(next(&main), Command::Left { client: 1 }));
    }

    #[test]
    fn instance_paths_do_not_overlap_or_escape() {
        let folders = Folders::under(Path::new("example"));
        let first = folders.octo_instance("10000-00001").unwrap();
        let second = folders.octo_instance(OTHER).unwrap();
        assert_ne!(first.settings, second.settings);
        assert_ne!(first.state, second.state);
        assert_ne!(first.profiles, second.profiles);
        assert_ne!(first.before_write, second.before_write);
        assert!(folders.octo_instance("../settings").is_none());
        assert!(folders.octo_instance("00000-00000").is_none());
    }
}
