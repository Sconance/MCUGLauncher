use std::{
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

use reqwest::blocking::Client;

use super::{
    Error, Login,
    auth::{self, DeviceCode, Poll},
    store::AccountRecord,
    xbox,
};

#[derive(Clone)]
pub(crate) enum Status {
    Awaiting { url: String, user_code: String },
    Succeeded(String),
    Failed(std::sync::Arc<crate::model::ApiError>),
    Cancelled,
    Expired,
}

struct State {
    status: Status,
    finished: Option<Instant>,
}

pub(crate) struct Session {
    state: Mutex<State>,
    changed: Condvar,
}

impl Session {
    pub fn new(code: &DeviceCode) -> Self {
        Self {
            state: Mutex::new(State {
                status: Status::Awaiting {
                    url: code.url().into(),
                    user_code: code.user_code.clone(),
                },
                finished: None,
            }),
            changed: Condvar::new(),
        }
    }

    pub fn status(&self) -> Status {
        self.state.lock().unwrap().status.clone()
    }

    pub fn retain(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .finished
            .is_none_or(|time| time.elapsed() < Duration::from_secs(600))
    }

    pub fn cancel(&self) -> Status {
        self.finish(|| Status::Cancelled)
    }

    fn finish(&self, terminal: impl FnOnce() -> Status) -> Status {
        let mut state = self.state.lock().unwrap();
        if state.finished.is_none() {
            state.status = terminal();
            state.finished = Some(Instant::now());
            self.changed.notify_all();
        }
        state.status.clone()
    }

    fn wait(&self, duration: Duration) -> bool {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, duration, |state| state.finished.is_none())
            .unwrap();
        state.finished.is_none()
    }

    fn check_active(&self) -> Result<(), Error> {
        if self.state.lock().unwrap().finished.is_none() {
            Ok(())
        } else {
            Err(Error::auth("登录会话已结束。"))
        }
    }

    pub fn run(&self, client: &Client, code: &DeviceCode, save: impl FnOnce(Login)) {
        match self.authorize(client, code) {
            Ok(Some(login)) => save(login),
            Ok(None) => {
                self.finish(|| Status::Expired);
            }
            Err(error) => {
                self.finish(|| Status::Failed(std::sync::Arc::new((&error).into())));
            }
        }
    }

    pub fn complete(&self, save: impl FnOnce() -> Result<String, crate::model::ApiError>) {
        self.finish(|| match save() {
            Ok(id) => Status::Succeeded(id),
            Err(error) => Status::Failed(error.into()),
        });
    }

    fn authorize(&self, client: &Client, code: &DeviceCode) -> Result<Option<Login>, Error> {
        let start = Instant::now();
        let lifetime = Duration::from_secs(code.expires_in);
        let mut interval = code.interval();
        let tokens = loop {
            if !self.wait(interval.min(lifetime.saturating_sub(start.elapsed())))
                || start.elapsed() >= lifetime
            {
                return Ok(None);
            }
            match auth::poll(client, code)? {
                Poll::Authorized(tokens) => break tokens,
                Poll::Pending => {}
                Poll::SlowDown => interval = interval.saturating_add(Duration::from_secs(5)),
                Poll::Expired => return Ok(None),
            }
        };
        let refresh_token = tokens
            .refresh_token
            .filter(|token| !token.is_empty())
            .ok_or_else(|| Error::invalid_response("Microsoft OAuth"))?;
        let minecraft = xbox::exchange(client, &tokens.access_token, &|| self.check_active())?;
        self.check_active()?;
        let profile = xbox::profile(client, &minecraft.access_token)?;
        let account = AccountRecord::new(profile.id, profile.name)?;
        Ok(Some(Login {
            account,
            refresh_token,
            minecraft,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let code = serde_json::from_value(serde_json::json!({
            "device_code": "secret", "user_code": "ABCD", "expires_in": 60,
            "verification_uri": "https://microsoft.com/link"
        }))
        .unwrap();
        Session::new(&code)
    }

    #[test]
    fn cancellation_wakes_waiter_and_prevents_late_saving() {
        let session = session();
        assert!(matches!(session.status(), Status::Awaiting { .. }));
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| session.wait(Duration::from_secs(60)));
            assert!(matches!(session.cancel(), Status::Cancelled));
            assert!(!waiter.join().unwrap());
        });
        assert!(matches!(
            session.finish(|| panic!("cancelled login tried to save")),
            Status::Cancelled
        ));
    }

    #[test]
    fn terminal_states_are_preserved() {
        for status in [
            Status::Succeeded("id".into()),
            Status::Expired,
            Status::Failed(std::sync::Arc::new((&Error::auth("denied")).into())),
        ] {
            let session = session();
            let expected = std::mem::discriminant(&status);
            session.finish(|| status);
            assert_eq!(std::mem::discriminant(&session.cancel()), expected);
        }
    }
}
