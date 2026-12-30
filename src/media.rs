use pulse_ui::{Latest, egui::Context};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Media::{
        Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
        MediaPlaybackType,
    },
    Win32::{
        Foundation::ERROR_TIMEOUT,
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::{Error, HRESULT, HSTRING, Result as WinResult, RuntimeType},
};
use windows_future::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Previous,
    Play,
    Pause,
    Toggle,
    Next,
    Stop,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Previous => "Previous",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Toggle => "Play / Pause",
            Self::Next => "Next",
            Self::Stop => "Stop",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub source: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub subtitle: String,
    status: Status,
    kind: Option<MediaPlaybackType>,
    enabled: Vec<Action>,
}

impl Track {
    pub fn status(&self) -> &'static str {
        match self.status {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
            Status::Changing => "Changing",
            Status::Opened => "Open",
            _ => "Unavailable",
        }
    }

    pub fn play_pause(&self) -> Action {
        let action = if self.status == Status::Playing {
            Action::Pause
        } else {
            Action::Play
        };
        if !self.enabled.contains(&action) && self.enabled.contains(&Action::Toggle) {
            Action::Toggle
        } else {
            action
        }
    }

    pub fn blocked(&self) -> Option<&'static str> {
        if self.source.is_empty() || self.title.is_empty() {
            return Some("The player hasn't shared enough information to identify this session.");
        }
        // GSMTC has no universal call flag. Be conservative for conferencing apps
        // and for calls published by browsers as ordinary media.
        let source = self.source.to_lowercase();
        if [
            "teams",
            "skype",
            "zoom",
            "webex",
            "discord",
            "slack",
            "whatsapp",
            "phoneexperiencehost",
            "yourphone",
            "facetime",
            "ringcentral",
            "googlemeet",
            "ciscocollabhost",
            "messenger",
            "telegram",
            "signal.exe",
            "phonelink",
        ]
        .iter()
        .any(|app| source.contains(app))
            || [&self.title, &self.subtitle, &self.artist]
                .into_iter()
                .any(|field| {
                    let lower = field.to_lowercase();
                    lower.contains("meet.google.com")
                        || lower.contains("google meet")
                        || lower.starts_with("meet - ")
                        || lower.contains("teams.microsoft")
                        || lower.contains("zoom.us")
                        || lower.split(|c: char| !c.is_alphanumeric()).any(|word| {
                            matches!(
                                word,
                                "meeting"
                                    | "call"
                                    | "calling"
                                    | "conference"
                                    | "webex"
                                    | "facetime"
                            )
                        })
                })
        {
            return Some("Possible call or communications app. Use its own controls.");
        }
        if !matches!(
            self.status,
            Status::Playing | Status::Paused | Status::Opened | Status::Stopped
        ) || self.kind == Some(MediaPlaybackType::Image)
            || self.enabled.is_empty()
        {
            return Some("This session is not offering media controls right now.");
        }
        None
    }

    pub fn supports(&self, action: Action) -> bool {
        self.blocked().is_none()
            && self.enabled.contains(&action)
            && (matches!(action, Action::Previous | Action::Next | Action::Stop)
                || self.play_pause() == action)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u64,
    pub track: Track,
}

struct Request {
    row: Row,
    action: Action,
    at: Instant,
}

trait Transport: PartialEq {
    fn read(&self) -> Track;
    fn send(&self, action: Action) -> WinResult<bool>;
}

// Keep the actual session objects alive. App IDs, titles and list positions
// are not unique, and Windows can change the current player at any time.
struct Sessions<T> {
    entries: Vec<(u64, T)>,
    next: u64,
}

impl<T: Transport> Sessions<T> {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            next: 1,
        }
    }

    fn reconcile(&mut self, fresh: Vec<T>) {
        self.entries.retain(|(_, object)| fresh.contains(object));
        for session in fresh {
            if !self.entries.iter().any(|(_, object)| *object == session) {
                self.entries.push((self.next, session));
                self.next += 1;
            }
        }
    }

    fn rows(&self) -> Vec<Row> {
        self.entries
            .iter()
            .map(|(id, object)| Row {
                id: *id,
                track: object.read(),
            })
            .collect()
    }

    fn dispatch(
        &self,
        request: Request,
        still_current: impl FnOnce() -> bool,
    ) -> Result<String, String> {
        let (_, target) = self
            .entries
            .iter()
            .find(|(id, _)| *id == request.row.id)
            .ok_or("The selected session ended. Select a player again.")?;
        let track = target.read();
        if !still_current()
            || request.at.elapsed() > Duration::from_secs(5)
            || track != request.row.track
        {
            return Err("Playback changed. Review the selection and try again.".into());
        }
        if !track.supports(request.action) {
            return Err("That action isn't available for this session.".into());
        }
        match target.send(request.action) {
            Ok(true) => Ok(format!(
                "{} sent to session #{}.",
                request.action.label(),
                request.row.id
            )),
            Ok(false) => Err("The selected player declined the request.".into()),
            Err(e) => Err(format!("The selected player did not respond: {e}")),
        }
    }
}

fn wait<T: RuntimeType + 'static>(op: IAsyncOperation<T>) -> WinResult<T> {
    if op.Status()? == AsyncStatus::Started {
        let (done, rx) = mpsc::sync_channel(1);
        op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
            let _ = done.try_send(());
            Ok(())
        }))?;
        if rx.recv_timeout(Duration::from_secs(3)).is_err() {
            let _ = op.Cancel();
            return Err(Error::from_hresult(HRESULT::from_win32(ERROR_TIMEOUT.0)));
        }
    }
    op.GetResults()
}

fn text(value: WinResult<HSTRING>) -> String {
    value
        .unwrap_or_default()
        .to_string_lossy()
        .trim()
        .to_owned()
}

impl Transport for Session {
    fn read(&self) -> Track {
        let mut track = Track {
            source: text(self.SourceAppUserModelId()),
            ..Track::default()
        };
        if let Ok(props) = self.TryGetMediaPropertiesAsync().and_then(wait) {
            track.title = text(props.Title());
            track.artist = text(props.Artist());
            if track.artist.is_empty() {
                track.artist = text(props.AlbumArtist());
            }
            track.album = text(props.AlbumTitle());
            track.subtitle = text(props.Subtitle());
            track.kind = props.PlaybackType().and_then(|kind| kind.Value()).ok();
        }
        if let Ok(info) = self.GetPlaybackInfo() {
            track.status = info.PlaybackStatus().unwrap_or_default();
            if let Ok(c) = info.Controls() {
                for (action, enabled) in [
                    (Action::Play, c.IsPlayEnabled()),
                    (Action::Pause, c.IsPauseEnabled()),
                    (Action::Toggle, c.IsPlayPauseToggleEnabled()),
                    (Action::Previous, c.IsPreviousEnabled()),
                    (Action::Next, c.IsNextEnabled()),
                    (Action::Stop, c.IsStopEnabled()),
                ] {
                    if enabled.unwrap_or(false) {
                        track.enabled.push(action);
                    }
                }
            }
        }
        track
    }

    fn send(&self, action: Action) -> WinResult<bool> {
        wait(match action {
            Action::Play => self.TryPlayAsync(),
            Action::Pause => self.TryPauseAsync(),
            Action::Toggle => self.TryTogglePlayPauseAsync(),
            Action::Previous => self.TrySkipPreviousAsync(),
            Action::Next => self.TrySkipNextAsync(),
            Action::Stop => self.TryStopAsync(),
        }?)
    }
}

type Snapshot = Arc<Latest<Result<Vec<Row>, String>>>;
type Reply = Arc<Latest<Result<String, String>>>;

fn serve(
    rx: mpsc::Receiver<Request>,
    frame: &Snapshot,
    reply: &Reply,
    active: &AtomicBool,
) -> WinResult<()> {
    let manager = wait(Manager::RequestAsync()?)?;
    let changed = Arc::new(AtomicBool::new(true));
    let flag = changed.clone();
    let token = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        Ok(())
    }))?;
    let mut sessions = Sessions::new();
    let mut request = None;
    let result = (|| {
        loop {
            if !active.load(Ordering::Acquire) {
                return Ok(());
            }
            if changed.swap(false, Ordering::AcqRel) {
                let list = manager.GetSessions()?;
                let fresh = (0..list.Size()?)
                    .map(|i| list.GetAt(i))
                    .collect::<WinResult<Vec<_>>>()?;
                sessions.reconcile(fresh);
            }
            if let Some(command) = request.take() {
                reply.post(sessions.dispatch(command, || {
                    active.load(Ordering::Acquire) && !changed.load(Ordering::Acquire)
                }));
            }
            frame.post(Ok(sessions.rows()));
            match rx.recv_timeout(Duration::from_millis(1200)) {
                Ok(command) => request = Some(command),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    })();
    let _ = manager.RemoveSessionsChanged(token);
    result
}

pub struct Worker {
    pub frame: Snapshot,
    pub reply: Reply,
    sender: mpsc::SyncSender<Request>,
    active: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

impl Worker {
    pub fn start(ctx: &Context) -> Self {
        let frame = Latest::new(ctx);
        let reply = Latest::new(ctx);
        let active = Arc::new(AtomicBool::new(true));
        let (sender, rx) = mpsc::sync_channel(1);
        let worker = Self {
            frame: frame.clone(),
            reply: reply.clone(),
            sender,
            active: active.clone(),
        };
        std::thread::spawn(move || {
            let result = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.and_then(|()| {
                let result = serve(rx, &frame, &reply, &active);
                unsafe { RoUninitialize() };
                result
            });
            if let Err(e) = result {
                frame.post(Err(format!("Windows media sessions unavailable: {e}")));
            }
        });
        worker
    }

    pub fn send(&self, row: &Row, action: Action) -> bool {
        self.sender
            .try_send(Request {
                row: row.clone(),
                action,
                at: Instant::now(),
            })
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    struct Player {
        track: Track,
        received: Vec<Action>,
        accepts: bool,
    }

    #[derive(Clone)]
    struct Fake(Rc<RefCell<Player>>);

    impl PartialEq for Fake {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    impl Transport for Fake {
        fn read(&self) -> Track {
            self.0.borrow().track.clone()
        }

        fn send(&self, action: Action) -> WinResult<bool> {
            let mut player = self.0.borrow_mut();
            player.received.push(action);
            Ok(player.accepts)
        }
    }

    fn player() -> Fake {
        Fake(Rc::new(RefCell::new(Player {
            track: Track {
                source: "browser.exe".into(),
                title: "Lecture".into(),
                status: Status::Playing,
                enabled: vec![Action::Play, Action::Pause, Action::Previous, Action::Next],
                ..Track::default()
            },
            received: Vec::new(),
            accepts: true,
        })))
    }

    fn request(row: &Row, action: Action) -> Request {
        Request {
            row: row.clone(),
            action,
            at: Instant::now(),
        }
    }

    #[test]
    fn same_app_and_title_never_route_by_name_order_or_current_player() {
        let (first, selected, replacement) = (player(), player(), player());
        let mut sessions = Sessions::new();
        sessions.reconcile(vec![first.clone(), selected.clone()]);
        let row = &sessions.rows()[1];
        sessions.reconcile(vec![selected.clone(), first.clone()]);
        for action in [row.track.play_pause(), Action::Previous, Action::Next] {
            sessions.dispatch(request(row, action), || true).unwrap();
        }
        sessions.reconcile(vec![first.clone(), replacement.clone()]);
        assert!(
            sessions
                .dispatch(request(row, Action::Pause), || true)
                .is_err()
        );
        assert!(first.0.borrow().received.is_empty());
        assert!(replacement.0.borrow().received.is_empty());
        assert_eq!(
            selected.0.borrow().received,
            [Action::Pause, Action::Previous, Action::Next]
        );
    }

    #[test]
    fn stale_controls_changes_and_possible_calls_fail_closed() {
        let selected = player();
        let mut sessions = Sessions::new();
        sessions.reconcile(vec![selected.clone()]);
        let row = &sessions.rows()[0];
        assert!(
            sessions
                .dispatch(request(row, Action::Stop), || true)
                .is_err()
        );
        assert!(
            sessions
                .dispatch(request(row, Action::Next), || false)
                .is_err()
        );
        selected.0.borrow_mut().track.status = Status::Paused;
        assert!(
            sessions
                .dispatch(request(row, Action::Pause), || true)
                .is_err()
        );
        for (source, title) in [
            ("browser.exe", "Daily meeting"),
            ("browser.exe", "Incoming call"),
            ("browser.exe", "Meet - abc-defg-hij"),
            ("MSTeams_123!Teams", "Design"),
            ("browser.exe", ""),
        ] {
            selected.0.borrow_mut().track.source = source.into();
            selected.0.borrow_mut().track.title = title.into();
            assert!(
                sessions
                    .dispatch(request(&sessions.rows()[0], Action::Play), || true)
                    .is_err()
            );
        }
        assert!(selected.0.borrow().received.is_empty());
    }

    #[test]
    fn toggle_only_player_is_rechecked_and_refusal_never_retries() {
        let selected = player();
        let mut sessions = Sessions::new();
        sessions.reconcile(vec![selected.clone()]);
        selected.0.borrow_mut().track.enabled = vec![Action::Toggle];
        let row = &sessions.rows()[0];
        selected.0.borrow_mut().track.title = "Other video".into();
        assert!(
            sessions
                .dispatch(request(row, row.track.play_pause()), || true)
                .is_err()
        );
        selected.0.borrow_mut().accepts = false;
        let row = &sessions.rows()[0];
        assert!(
            sessions
                .dispatch(request(row, row.track.play_pause()), || true)
                .is_err()
        );
        assert_eq!(selected.0.borrow().received, [Action::Toggle]);
    }
}
