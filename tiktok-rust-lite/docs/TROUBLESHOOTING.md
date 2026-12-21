# Troubleshooting Studio Lite

Start with a short recording of the same scene. If you are already live, check the stream on another device. Note whether the issue affects Preview, Program, the recording or the viewer feed.

| Symptom | What to check |
| --- | --- |
| Preview stutters during a game | Try **View > Low Power Preview**. In the development build, **Compatibility Preview (8 FPS)** reduces preview updates further. Eco Mode pauses the preview. |
| A source looks larger after switching scenes | Compare its position and dimensions before and after the switch. Include both the editor view and the viewer output in your report. |
| The camera is unavailable | Check Windows camera permissions, the privacy shutter and any other app using the camera. In development builds check **Tools > Extension Hub**. |
| A phone will not connect | Follow the [Mobile Casting guide](USER_GUIDE.md#mobile-casting-optional) for your device and connection type. |
| A highlight is missing | Check that the room supports highlights and has been live for at least two minutes. TikTok processes accepted requests. |
| The whole PC freezes | Stop testing if the system becomes unstable. After restart, preserve the preceding session log and check Windows Reliability Monitor for display driver or hardware errors at the same time. |

## Find the right log

In development builds, **Help > Open Error Log** opens the current session. **Help > Open Log Folder** shows the current file and up to 20 archives. If the app restarted, choose the file that covers the incident. Log timestamps ending in `Z` are UTC.

Include the app version, approximate time and time zone, GPU and driver, encoder, output resolution, FPS and reproduction steps. Share only the relevant lines after removing private data. Never post session cookies, stream keys or a profile export in a public issue.

[User guide](USER_GUIDE.md) · [Security reports](../SECURITY.md)
