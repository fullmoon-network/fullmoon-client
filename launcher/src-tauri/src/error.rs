use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),

    #[error("{0}")]
    Json(#[from] serde_json::Error),

    #[error("network: {0}")]
    Http(#[from] reqwest::Error),

    #[error("{0} not found")]
    NotFound(String),

    #[error("{0}")]
    Invalid(String),

    #[error("render cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// Clip commands and events cross into the webview. Keep the detailed reason
/// in the native log and expose only stable codes the UI already maps to
/// localized copy: "hotkey" for a rejected shortcut, "busy" for a protected
/// clip, and "failed" for everything else.
pub fn clip_ui_error(err: Error) -> Error {
    let code = match &err {
        Error::Invalid(reason) if reason == "hotkey" => "hotkey",
        Error::Invalid(reason) if reason == "busy" => "busy",
        _ => "failed",
    };
    eprintln!("[clips] command error: {err}");
    Error::Invalid(code.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_ui_errors_never_forward_capture_wiring() {
        let raw = clip_ui_error(Error::Invalid(
            "OBS rejected the password at ws://127.0.0.1:4466".into(),
        ));
        assert_eq!(raw.to_string(), "failed");
        assert_eq!(
            clip_ui_error(Error::Invalid("hotkey".into())).to_string(),
            "hotkey"
        );
        assert_eq!(
            clip_ui_error(Error::Invalid("busy".into())).to_string(),
            "busy"
        );
    }
}
