//! A codec being compiled into FFmpeg does not mean a device is usable.
//! Try one frame, then let the supervisor verify the actual output in OBS.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

pub fn background(program: &Path) -> Command {
    #[cfg(unix)]
    let mut command = {
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "12"]).arg(program);
        c
    };
    #[cfg(windows)]
    let mut command = {
        let mut c = Command::new(program);
        c.creation_flags(0x0800_4000);
        c
    };
    command.env("OPENBLAS_NUM_THREADS", "1").kill_on_drop(true).stdin(Stdio::null());
    command
}

pub async fn idle() {
    while crate::recorder::playing() {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

const GPU: &[(&str, &str)] = &[
    ("h264_nvenc", "obs_nvenc_h264_tex"),
    ("h264_amf", "h264_texture_amf"),
    ("h264_qsv", "obs_qsv11_v2"),
    (
        "h264_videotoolbox",
        "com.apple.videotoolbox.videoencoder.ave.avc",
    ),
    ("h264_vaapi", "ffmpeg_vaapi"),
];

pub async fn candidates(ffmpeg: &Path) -> Vec<&'static str> {
    let mut available = vec![];
    for &(codec, id) in GPU {
        let mut cmd = background(ffmpeg);
        if codec == "h264_vaapi" {
            cmd.args(["-vaapi_device", "/dev/dri/renderD128"]);
        }
        cmd.args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=1280x720:rate=30",
            "-frames:v",
            "1",
            "-threads",
            "1",
        ]);
        if codec == "h264_vaapi" {
            cmd.args(["-vf", "format=nv12,hwupload"]);
        }
        if codec == "h264_videotoolbox" {
            cmd.args(["-allow_sw", "0"]);
        }
        cmd.args(["-c:v", codec, "-f", "null", "-"])
            .stderr(Stdio::null())
            .stdout(Stdio::null());
        if matches!(tokio::time::timeout(Duration::from_secs(3),cmd.status()).await,Ok(Ok(status)) if status.success())
        {
            available.push(id);
        }
    }
    available.push("obs_x264");
    available
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn absent_device_probe_always_leaves_a_software_fallback() {
        assert_eq!(
            super::candidates(std::path::Path::new("missing-ffmpeg-test")).await,
            vec!["obs_x264"]
        );
    }
}
