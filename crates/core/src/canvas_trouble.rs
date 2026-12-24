//! A canvas no GPU device can be made for (Android): the render thread makes one the way it
//! prefers, then the other way (the GPU's usual way or OpenGL ES: see [`make_either`]); a device
//! made that can't draw ([`never_draws`]: an old driver, a surface it can't set up) counts as none,
//! and the other way is tried next. When neither works a few tries in a row, the user is told once
//! ([`CanvasWatch`]) in place of a canvas left black, while the thread goes on trying.

/// What the user is told when no GPU device can be made to draw the canvas.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CanvasTrouble {
    pub title: String,
    pub message: String,
}

/// Tries in a row that made no device either way before the user is told (a window's surface can
/// be refused for a moment as it comes).
pub(crate) const TOLD_AFTER: u32 = 2;

/// A device from `make` (`true`: with OpenGL ES alone), made with OpenGL ES first when `gl_first`,
/// else the usual way first, and the other way when that fails; with whether it is OpenGL ES's.
/// When neither is made, both reasons.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn make_either<T>(
    gl_first: bool,
    mut make: impl FnMut(bool) -> Result<T, String>,
) -> Result<(T, bool), String> {
    let first = match make(gl_first) {
        Ok(d) => return Ok((d, gl_first)),
        Err(e) => e,
    };
    let way = |gl: bool| if gl { "with OpenGL ES" } else { "the usual way" };
    match make(!gl_first) {
        Ok(d) => {
            log::warn!("no GPU device {} ({first}): the canvas drawn {}", way(gl_first), way(!gl_first));
            Ok((d, !gl_first))
        }
        Err(second) => Err(format!("{first}; {}: {second}", way(!gl_first))),
    }
}

/// The one GPU backend a window's instance is made with: Vulkan the usual way, OpenGL ES when
/// `gl`; never both. A window takes one producer of pictures at a time, and a surface made on an
/// instance with both backends makes Vulkan's on the window as well, which connects the window at
/// once. Where the device then comes from OpenGL ES (a phone whose Vulkan GPU isn't offered), its
/// own surface is refused on that window every time it is set up (`EGL_BAD_ALLOC`), and the canvas
/// stays black.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn way_backends(gl: bool) -> tooncraft_gpu::wgpu::Backends {
    if gl { tooncraft_gpu::wgpu::Backends::GL } else { tooncraft_gpu::wgpu::Backends::VULKAN }
}

/// Times in a row an OpenGL ES device's window surface is refused as it is set up, before its
/// first frame, after which its frames are copied into the window (see [`copies_frames`]): about
/// half a second, well before the device counts as one that can't draw.
pub(crate) const COPIED_AFTER: u32 = 30;
const _: () = assert!(COPIED_AFTER < FIRST_FRAME_TRIES);

/// Whether a device draws its frames off the screen and copies each into the window's own buffer,
/// in the place of a surface on the window: one made with OpenGL ES (`gl_device`) that hasn't
/// `drew` a frame and whose surface was refused `unset` times in a row as it was set up (a driver
/// that makes no window surface). Never the usual way's: its surface holds the window, and the
/// device is made with OpenGL ES next.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn copies_frames(gl_device: bool, drew: bool, unset: u32) -> bool {
    gl_device && !drew && unset >= COPIED_AFTER
}

/// The log's line, once a window, when its frames are copied from then on.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn copied_line(name: &str, unset: u32) -> String {
    format!(
        "the window's surface was refused {unset} times in a row on OpenGL ES ({name}): the canvas is drawn off the \
         screen and each frame copied into the window from now on (slower)"
    )
}

/// Tries at a device's first frame that the window's surface refused (not set up, or no image
/// given) after which the device counts as one that can't draw (a second or two, each refused at
/// once).
pub(crate) const FIRST_FRAME_TRIES: u32 = 100;

/// How long a device's first frame may be kept waiting for an image of the window's in all, before
/// the device counts as one that can't draw. A driver can hold each try for its whole second and
/// then give none (the emulator's SwiftShader, whose wait for work already done never ends): a
/// hundred tries of those left the canvas without its layers for nearly two minutes.
pub(crate) const FIRST_FRAME_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether a device that hasn't `drew` a frame yet can't draw: its surface refused
/// [`FIRST_FRAME_TRIES`] tries at its first frame, those tries `waited` [`FIRST_FRAME_WAIT`] in all
/// for an image and got none, or making that frame gave `errors` (a driver
/// that can't run what it is given draws nothing, error after error).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn never_draws(drew: bool, refused: u32, waited: std::time::Duration, errors: u64) -> bool {
    !drew && (refused >= FIRST_FRAME_TRIES || waited >= FIRST_FRAME_WAIT || errors > 0)
}

/// Why a device made the usual way counts as one that can't draw when the check of its display
/// before its first frame finds nothing of the canvas shown (see [`display_unusable`]).
pub(crate) const UNSHOWN: &str = "its display drew nothing of a stand-in canvas before its first frame";

/// Whether a device whose display was checked before its first frame (`check`: see
/// `tooncraft_gpu::Renderer::check_display`) can't draw the canvas, and why: nothing of it showed
/// on a device made the usual way (`gl` false: a GPU whose driver takes the window and draws
/// nothing to see, no error said), and OpenGL ES is tried in its place. On OpenGL ES there is
/// nowhere else to go: it draws on, the check's line in the log all that comes of it.
pub(crate) fn display_unusable(check: tooncraft_gpu::DisplayCheck, gl: bool) -> Option<String> {
    (check == tooncraft_gpu::DisplayCheck::Blank && !gl).then(|| UNSHOWN.to_owned())
}

/// Checks, before a device's first frame, that what renderer `r` draws shows on `gpu` (made with
/// OpenGL ES alone when `gl`), as the render thread does once a device: what the check found,
/// said in the log, or why the device can't draw (see [`display_unusable`]).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn first_frame_check(
    r: &mut tooncraft_gpu::Renderer,
    gpu: &tooncraft_gpu::Gpu,
    gl: bool,
) -> Result<tooncraft_gpu::DisplayCheck, String> {
    let (check, took) = r.check_display(gpu);
    let info = gpu.adapter.get_info();
    let line = display_check_line(check, &format!("{:?}", info.backend), &info.name, gl, r.format(), took);
    if check == tooncraft_gpu::DisplayCheck::Shows {
        log::info!("{line}");
    } else {
        log::warn!("{line}");
    }
    display_unusable(check, gl).map_or(Ok(check), Err)
}

/// The log's line for the check of a device's display before its first frame: what showed, on
/// what (its `backend` and GPU `name`, how it was made), in the window's `format`, and how long
/// the check took.
fn display_check_line(
    check: tooncraft_gpu::DisplayCheck,
    backend: &str,
    name: &str,
    gl: bool,
    format: tooncraft_gpu::wgpu::TextureFormat,
    took: std::time::Duration,
) -> String {
    use tooncraft_gpu::DisplayCheck as D;
    let found = match check {
        D::Shows => "the canvas shows".to_owned(),
        D::Blank => "nothing of a stand-in canvas showed".to_owned(),
        D::Other([r, g, b, a]) => format!("a stand-in canvas showed in another colour ({r}, {g}, {b}, {a})"),
        D::Unread => "unread".to_owned(),
    };
    format!(
        "the canvas's display checked before its first frame: {found} (on {backend} ({name}), made {}, in {format:?}; \
         {:.1} ms)",
        made_way(gl),
        took.as_secs_f64() * 1000.0
    )
}

/// Whether the device made after one that can't draw (made with OpenGL ES alone when `gl`) is made
/// with OpenGL ES alone: the other way, or OpenGL ES alone again while frames are `copies`d into
/// the window (it takes no surface of the usual way's).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn way_after_unusable(gl: bool, copies: bool) -> bool {
    copies || !gl
}

/// What the log says after a GPU's name when its usual way isn't tried (see [`usual_way_crashes`]).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const USUAL_WAY_CRASHES: &str =
    "a GPU whose Vulkan driver crashes the app in native code soon after its device is made, the canvas black";

/// Whether the canvas's devices on the GPU named `name` are made with OpenGL ES, not the usual way
/// (`vulkan`: the usual way picked is Vulkan): a PowerVR Rogue GE8xxx (GE8100, GE8300, GE8320 and
/// the like) or a B-Series BXM (BXM-8-256), whose Vulkan driver took the app down a few seconds
/// after a project opened on every phone with one seen, before the canvas drew, a new version's
/// first run too.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn usual_way_crashes(vulkan: bool, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let ge8xxx =
        |word: &str| word.strip_prefix("ge8").is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()));
    vulkan
        && name.contains("powervr")
        && name.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| ge8xxx(word) || word == "bxm")
}

/// How long a device may go without its first frame shown before the log says so (once).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const NO_FRAME_TOLD_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

/// How a device was made, in the log's words: `gl`, with OpenGL ES alone.
fn made_way(gl: bool) -> &'static str {
    if gl { "with OpenGL ES alone" } else { "the usual way" }
}

/// The log's line for a device's first frame shown on the screen: the device's `backend` and GPU
/// `name`, how it was made (`gl`), the frame's `size` and `format`, and how long after the device
/// it came. A canvas reported black whose log has this line was drawn (the driver drew nothing
/// to see); one without it never reached the screen.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn first_frame_line(
    backend: &str,
    name: &str,
    gl: bool,
    size: (u32, u32),
    format: &str,
    took: std::time::Duration,
    window: std::time::Duration,
) -> String {
    format!(
        "the canvas's first frame shown: drawn on {backend} ({name}), made {}, {}\u{d7}{} in {format}, {} ms after its \
         device, {} ms after its window came (covered till then)",
        made_way(gl),
        size.0,
        size.1,
        took.as_millis(),
        window.as_millis()
    )
}

/// The log's line for a device that has shown no frame [`NO_FRAME_TOLD_AFTER`] after it was made:
/// what it is, how long it waited, and how often its surface refused and its GPU erred meanwhile.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn no_frame_line(
    backend: &str,
    name: &str,
    gl: bool,
    waited: std::time::Duration,
    refused: u32,
    errors: u64,
) -> String {
    format!(
        "the canvas has shown no frame {} ms after its device on {backend} ({name}) was made {}: its surface refused \
         {refused} time(s), {errors} GPU error(s)",
        waited.as_millis(),
        made_way(gl)
    )
}

/// Whether a device can be made for the canvas, and whether its failing has been told.
#[derive(Clone, Debug, Default)]
pub(crate) struct CanvasWatch {
    /// The tries in a row that made none, while they fail.
    failed: u32,
    told: bool,
}

impl CanvasWatch {
    /// A try made no device either way.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn failed(&mut self) {
        self.failed = self.failed.saturating_add(1);
    }

    /// A device was made: a failure after is told again.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn made(&mut self) {
        self.failed = 0;
        self.told = false;
    }

    /// What to tell, once [`TOLD_AFTER`] tries in a row made none, and not again until a device
    /// was made.
    pub(crate) fn take(&mut self) -> Option<CanvasTrouble> {
        if self.told || self.failed < TOLD_AFTER {
            return None;
        }
        self.told = true;
        Some(CanvasTrouble {
            title: "The Canvas Can't Be Shown".to_owned(),
            message: "This device's graphics couldn't be started to draw it, with Vulkan or with OpenGL ES. Your \
                      project is safe and saves as usual, and the canvas keeps trying to come on.\n\nClosing other \
                      apps or restarting the device may help. If it doesn't, share the log from Help."
                .to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tooncraft_gpu::wgpu;

    /// A window as Android has them, in a model: one producer connected at a time, a second
    /// refused (what EGL answers with `EGL_BAD_ALLOC`).
    #[derive(Default)]
    struct Window {
        connected: std::cell::Cell<bool>,
    }

    /// A producer connected to a [`Window`] until it is dropped.
    struct Connected<'a>(&'a Window);

    impl Window {
        fn connect(&self) -> Result<Connected<'_>, String> {
            if self.connected.replace(true) {
                return Err("the window is connected already".to_owned());
            }
            Ok(Connected(self))
        }
    }

    impl Drop for Connected<'_> {
        fn drop(&mut self) {
            self.0.connected.set(false);
        }
    }

    /// A device made on `window` from an instance with `backends`, in the model: a surface for
    /// each backend (Vulkan's connects the window as it is made), then the device on Vulkan when
    /// it has a GPU to offer (`vulkan_gpu`), else on OpenGL ES, whose surface connects the window
    /// as it is set up. What stays connected with the device.
    fn made_on(window: &Window, backends: wgpu::Backends, vulkan_gpu: bool) -> Result<Vec<Connected<'_>>, String> {
        let mut held = Vec::new();
        if backends.contains(wgpu::Backends::VULKAN) {
            held.push(window.connect()?);
            if vulkan_gpu {
                return Ok(held);
            }
        }
        if backends.contains(wgpu::Backends::GL) {
            held.push(window.connect().map_err(|e| format!("OpenGL ES's surface refused: {e}"))?);
            return Ok(held);
        }
        Err("no GPU".to_owned())
    }

    /// The black canvas of the PowerVR Rogue GE8300 and GE8320 phones: an instance with both
    /// backends made Vulkan's surface on the window, the device came from OpenGL ES (no Vulkan GPU
    /// offered), and OpenGL ES's own surface was refused every time. One backend alone each way
    /// leaves the window to the one that draws.
    #[test]
    fn a_window_is_taken_by_one_backend_alone_each_way() {
        for gl in [false, true] {
            assert_eq!(way_backends(gl).bits().count_ones(), 1, "one backend alone (OpenGL ES: {gl})");
        }
        assert!(way_backends(false).intersection(way_backends(true)).is_empty());
        assert_eq!(way_backends(true), wgpu::Backends::GL);
        let window = Window::default();
        // as it was: both backends, and no Vulkan GPU to use
        let both = made_on(&window, wgpu::Backends::all(), false);
        assert!(both.is_err_and(|e| e.contains("OpenGL ES's surface refused")));
        // one each way: the usual way finds no GPU and lets go of the window, OpenGL ES takes it
        let made = make_either(false, |gl| made_on(&window, way_backends(gl), false));
        assert!(made.is_ok_and(|(held, gl)| gl && held.len() == 1));
        // OpenGL ES first (as the run after), the same
        let made = make_either(true, |gl| made_on(&window, way_backends(gl), false));
        assert!(made.is_ok_and(|(held, gl)| gl && held.len() == 1));
        // and a Vulkan GPU that can be used keeps the window alone
        let made = make_either(false, |gl| made_on(&window, way_backends(gl), true));
        assert!(made.is_ok_and(|(held, gl)| !gl && held.len() == 1));
        assert!(!window.connected.get(), "every device let go of the window");
    }

    /// A driver that makes no window surface for OpenGL ES at all: after enough refusals in a row
    /// the frames are copied into the window. Not the usual way's device (OpenGL ES comes next),
    /// nor one that has drawn.
    #[test]
    fn frames_are_copied_once_opengl_ess_surface_is_refused_often_enough() {
        assert!(!copies_frames(true, false, 0));
        assert!(!copies_frames(true, false, COPIED_AFTER - 1));
        assert!(copies_frames(true, false, COPIED_AFTER));
        assert!(!copies_frames(false, false, COPIED_AFTER * 10));
        assert!(!copies_frames(true, true, COPIED_AFTER * 10));
        // (before the device counts as one that can't draw)
        assert!(!never_draws(false, COPIED_AFTER, std::time::Duration::ZERO, 0));
        let line = copied_line("PowerVR Rogue GE8300", COPIED_AFTER);
        assert!(line.contains("refused 30 times") && line.contains("PowerVR Rogue GE8300"), "{line}");
        assert!(line.contains("copied into the window"), "{line}");
    }

    /// The PowerVR Rogue GE8xxx's Vulkan driver crashed the app soon after a project opened, its
    /// canvas black, on each phone seen with one (the 32-bit library on Android 13 and 14): its
    /// canvas is drawn with OpenGL ES. Other GPUs, and its OpenGL ES, keep their way.
    #[test]
    fn a_powervr_ge8xxx_or_bxm_draws_the_canvas_with_opengl_es_and_other_gpus_the_usual_way() {
        for name in [
            "PowerVR Rogue GE8320",
            "PowerVR Rogue GE8322",
            "PowerVR Rogue GE8100",
            "powervr rogue ge8300",
            // a phone whose Vulkan driver crashed at each project opened (2026-12-07)
            "PowerVR BXM-8-256",
            "PowerVR B-Series BXM-8-256",
        ] {
            assert!(usual_way_crashes(true, name), "{name}");
            assert!(!usual_way_crashes(false, name), "{name} with OpenGL ES");
        }
        for name in [
            "PowerVR Rogue GM9446",
            "PowerVR B-Series BXE-4-32",
            "PowerVR BXMX-8-256",
            "PowerVR Rogue GE9115",
            "PowerVR Rogue GE83200",
            "Adreno (TM) 740",
            "Mali-G57 MC2",
            "GE8320",
            "",
        ] {
            assert!(!usual_way_crashes(true, name), "{name}");
        }
    }

    /// A device whose display draws nothing to see, no error said (a sibling app's canvas on a
    /// PowerVR's Vulkan showed the surround alone): the check before its first frame finds it, the
    /// device counts as one that can't draw, and the next is made with OpenGL ES; on OpenGL ES it
    /// draws on. On this machine's GPU the check the render thread makes passes, and finds a
    /// display made to draw nothing.
    #[test]
    fn a_device_whose_display_draws_nothing_is_left_for_opengl_es() {
        use tooncraft_gpu::DisplayCheck as D;
        assert_eq!(display_unusable(D::Blank, false).as_deref(), Some(UNSHOWN));
        assert_eq!(display_unusable(D::Blank, true), None, "nowhere else to go");
        for check in [D::Shows, D::Other([255, 0, 0, 255]), D::Unread] {
            assert_eq!(display_unusable(check, false), None, "{check:?}");
            assert_eq!(display_unusable(check, true), None, "{check:?}");
        }
        // the device after: the other way, or OpenGL ES alone again while frames are copied
        assert!(way_after_unusable(false, false));
        assert!(!way_after_unusable(true, false));
        assert!(way_after_unusable(true, true));
        let line = display_check_line(
            D::Blank,
            "Vulkan",
            "PowerVR Rogue GE8320",
            false,
            wgpu::TextureFormat::Rgba8Unorm,
            std::time::Duration::from_micros(3_240),
        );
        assert_eq!(
            line,
            "the canvas's display checked before its first frame: nothing of a stand-in canvas showed (on Vulkan \
             (PowerVR Rogue GE8320), made the usual way, in Rgba8Unorm; 3.2 ms)"
        );
        // the check as the render thread makes it, on this machine's GPU (none: the rest is shown)
        let gpu = match tooncraft_gpu::Gpu::headless() {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipped on the GPU: {e}");
                return;
            }
        };
        let mut r = tooncraft_gpu::Renderer::new(&gpu.device, tooncraft_gpu::COPIED_FORMAT);
        assert_eq!(first_frame_check(&mut r, &gpu, false), Ok(D::Shows));
        assert_eq!(first_frame_check(&mut r, &gpu, true), Ok(D::Shows));
        r.emulate_blank_display(true);
        assert_eq!(first_frame_check(&mut r, &gpu, false), Err(UNSHOWN.to_owned()));
        assert_eq!(first_frame_check(&mut r, &gpu, true), Ok(D::Blank));
    }

    /// The usual way first; OpenGL ES when it fails; told nothing until both fail
    /// [`TOLD_AFTER`] tries in a row, then once until a device is made again.
    #[test]
    fn a_canvas_with_no_device_either_way_is_told_once_after_a_few_tries() {
        let mut tried = Vec::new();
        let made = make_either(false, |gl| {
            tried.push(gl);
            if gl { Ok("gles") } else { Err("no Vulkan".to_owned()) }
        });
        assert_eq!(made, Ok(("gles", true)));
        assert_eq!(tried, [false, true]);

        // OpenGL ES first (devices lost before their first frame), the usual way after
        tried.clear();
        let made = make_either(true, |gl| {
            tried.push(gl);
            if gl { Err("no EGL".to_owned()) } else { Ok("vulkan") }
        });
        assert_eq!(made, Ok(("vulkan", false)));
        assert_eq!(tried, [true, false]);

        // a device the preferred way: the other never tried
        tried.clear();
        assert_eq!(
            make_either(false, |gl| {
                tried.push(gl);
                Ok::<_, String>(1)
            }),
            Ok((1, false))
        );
        assert_eq!(tried, [false]);

        let neither =
            make_either(false, |gl| Err::<(), _>(if gl { "no EGL".to_owned() } else { "no Vulkan".to_owned() }));
        assert_eq!(neither, Err("no Vulkan; with OpenGL ES: no EGL".to_owned()));

        let mut w = CanvasWatch::default();
        assert_eq!(w.take(), None);
        w.failed();
        assert_eq!(w.take(), None, "a first failure can be the surface refused for a moment");
        w.failed();
        let told = w.take().expect("told after two tries");
        assert_eq!(told.title, "The Canvas Can't Be Shown");
        assert!(told.message.contains("OpenGL ES") && told.message.contains("Your project is safe"));
        w.failed();
        assert_eq!(w.take(), None, "told once while it fails");
        // a device made, then lost and none made again: told again
        w.made();
        assert_eq!(w.take(), None);
        w.failed();
        w.failed();
        assert!(w.take().is_some());
    }

    /// A device made whose surface never gives an image, or whose first frame errs, can't draw;
    /// once it drew, neither counts (a lost device is made again its own way).
    #[test]
    fn a_device_whose_first_frame_never_comes_or_errs_never_draws() {
        let at_once = std::time::Duration::ZERO;
        assert!(!never_draws(false, 0, at_once, 0));
        assert!(
            !never_draws(false, FIRST_FRAME_TRIES - 1, at_once, 0),
            "a surface refused a while as the window comes"
        );
        assert!(never_draws(false, FIRST_FRAME_TRIES, at_once, 0));
        assert!(never_draws(false, 0, at_once, 1));
        assert!(!never_draws(true, FIRST_FRAME_TRIES, FIRST_FRAME_WAIT * 2, 3));
    }

    /// The canvas on the emulator's SwiftShader: every try for the window's first image held for a
    /// second, then refused, the layers and strokes hidden for the hundred seconds a hundred tries
    /// took. The other way is tried within seconds; a GPU busy for a moment keeps its way.
    #[test]
    fn a_surface_that_holds_each_try_for_a_second_is_given_up_within_seconds() {
        let held = std::time::Duration::from_secs(1);
        let given_up = (0..).find(|&n| never_draws(false, n, held * n, 0)).unwrap();
        assert!(held * given_up <= std::time::Duration::from_secs(6), "given up after {given_up} s");
        assert!(given_up >= 4, "a busy GPU's first image waited on for only {given_up} s");
    }

    /// A canvas reported black: the log says what its device is, how it was made, and whether a
    /// frame of it ever reached the screen.
    #[test]
    fn the_log_says_what_draws_the_canvas_and_whether_a_frame_was_shown() {
        let shown = first_frame_line(
            "Gl",
            "PowerVR Rogue GE8320",
            false,
            (1024, 516),
            "Rgba8Unorm",
            std::time::Duration::from_millis(212),
            std::time::Duration::from_millis(1840),
        );
        assert_eq!(
            shown,
            "the canvas's first frame shown: drawn on Gl (PowerVR Rogue GE8320), made the usual way, 1024\u{d7}516 in \
             Rgba8Unorm, 212 ms after its device, 1840 ms after its window came (covered till then)"
        );
        let none = no_frame_line("Vulkan", "PowerVR Rogue GE8320", true, NO_FRAME_TOLD_AFTER, 7, 2);
        assert_eq!(
            none,
            "the canvas has shown no frame 5000 ms after its device on Vulkan (PowerVR Rogue GE8320) was made with \
             OpenGL ES alone: its surface refused 7 time(s), 2 GPU error(s)"
        );
    }
}
