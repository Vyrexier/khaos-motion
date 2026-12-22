//! The phone's pictures and videos (Vault: 75 - Mobile). A NativeActivity can't get the result of
//! the system picker, so the app lists MediaStore itself (JNI), shows its own grid, and copies the
//! picked file into the app's folder so the project keeps working if the original goes away.
//! On the PC preview it lists the user's Pictures and Videos folders instead.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Debug)]
pub struct Item {
    /// content:// URI on Android, a file path on the PC
    pub uri: String,
    pub name: String,
    pub video: bool,
    /// seconds (videos)
    pub duration: f64,
}

pub enum Msg {
    List(Result<Vec<Item>, String>),
    Thumb(usize, Option<([usize; 2], Vec<u8>)>),
    /// the copied file, or why it failed
    Imported(Result<PathBuf, String>),
}

/// Runs the slow calls on their own threads and hands results back to the UI.
pub struct Worker {
    tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    /// thumbnails wanted, newest request first (what is on screen now)
    want: std::sync::Arc<std::sync::Mutex<Vec<(usize, String, bool)>>>,
}

impl Worker {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let want: std::sync::Arc<std::sync::Mutex<Vec<(usize, String, bool)>>> = Default::default();
        // one thread makes thumbnails for whatever the grid shows, the latest asked first
        let (w, t) = (want.clone(), tx.clone());
        std::thread::spawn(move || {
            loop {
                let next = w.lock().ok().and_then(|mut v| v.pop());
                match next {
                    Some((i, uri, video)) => {
                        if t.send(Msg::Thumb(i, thumb(&uri, video))).is_err() {
                            return;
                        }
                    }
                    None => std::thread::sleep(std::time::Duration::from_millis(30)),
                }
            }
        });
        Worker { tx, rx, want }
    }

    /// ask for a thumbnail; the newest asks are made first (cells scrolled past wait)
    pub fn want_thumb(&self, i: usize, uri: &str, video: bool) {
        if let Ok(mut v) = self.want.lock() {
            v.retain(|w| w.0 != i);
            v.push((i, uri.to_owned(), video));
        }
    }

    pub fn list(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::List(list()));
        });
    }

    pub fn import(&self, item: Item, dir: PathBuf) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Imported(copy_in(&item, &dir)));
        });
    }
}

/// Where a picked file is kept: `<data>/media/<unique>.<ext>`.
fn dest(item: &Item, dir: &Path) -> PathBuf {
    let ext = Path::new(&item.name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| if item.video { "mp4".into() } else { "jpg".into() });
    dir.join("media").join(format!("{}.{ext}", uuid::Uuid::new_v4().simple()))
}

#[cfg(not(target_os = "android"))]
mod platform {
    use super::Item;
    use km_core::project::MediaKind;
    use std::path::{Path, PathBuf};

    pub fn granted() -> bool {
        true
    }

    pub fn request() {}

    pub fn list() -> Result<Vec<Item>, String> {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).ok_or("no home folder")?;
        let mut files: Vec<(std::time::SystemTime, Item)> = Vec::new();
        for dir in ["Pictures", "Videos", "Desktop"] {
            let Ok(rd) = std::fs::read_dir(home.join(dir)) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let kind = MediaKind::from_path(&p);
                if !matches!(kind, MediaKind::Image | MediaKind::Video) {
                    continue;
                }
                let when = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                files.push((when, Item { uri: p.to_string_lossy().into_owned(), name, video: kind == MediaKind::Video, duration: 0.0 }));
            }
        }
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        Ok(files.into_iter().take(300).map(|f| f.1).collect())
    }

    pub fn thumb(uri: &str, video: bool) -> Option<([usize; 2], Vec<u8>)> {
        if video {
            return None;
        }
        let img = image::open(uri).ok()?.thumbnail(256, 256).to_rgba8();
        Some(([img.width() as usize, img.height() as usize], img.into_raw()))
    }

    pub fn copy(uri: &str, to: &Path) -> Result<(), String> {
        std::fs::copy(uri, to).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Off Android the exported file just stays where it was written.
    pub fn publish(path: &Path, _mime: &str, _folder: &str) -> Result<String, String> {
        Ok(path.display().to_string())
    }
}

#[cfg(target_os = "android")]
mod platform {
    use super::Item;
    use jni::objects::{JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::io::Write;
    use std::path::Path;

    static APP: std::sync::OnceLock<winit::platform::android::activity::AndroidApp> = std::sync::OnceLock::new();

    /// The running app, for its Activity: ndk_context's context is the Application, which has no
    /// requestPermissions (the prompt never showed).
    pub fn set_app(app: winit::platform::android::activity::AndroidApp) {
        let _ = APP.set(app);
    }

    /// Through the Java UI thread: `AndroidApp::set_window_flags` waits for a lock the event loop
    /// holds while a frame is drawn, so calling it from here froze the app.
    pub fn keep_screen_on(on: bool) {
        const FLAG_KEEP_SCREEN_ON: i32 = 0x80;
        let Some(app) = APP.get() else { return };
        app.run_on_java_main_thread(Box::new(move || {
            let r = with_env(|env, act| {
                let window = env.call_method(act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
                env.call_method(&window, if on { "addFlags" } else { "clearFlags" }, "(I)V", &[JValue::Int(FLAG_KEEP_SCREEN_ON)])?;
                Ok(())
            });
            if let Err(e) = r {
                log::warn!("keep the screen on: {e}");
            }
        }));
    }

    pub fn leave() {
        if let Err(e) = with_env(|env, act| env.call_method(act, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)]).map(|_| ())) {
            log::warn!("leave: {e}");
        }
    }

    /// Run `f` with a JNI env on this thread and the activity.
    fn with_env<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Result<R, String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        // asked fresh each time: the Activity is a new object after the phone turns; the glue owns
        // the reference, never deleted here
        let ptr = APP.get().map(|a| a.activity_as_ptr()).unwrap_or(ctx.context());
        let activity = unsafe { JObject::from_raw(ptr.cast()) };
        let r = f(&mut env, &activity);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        r.map_err(|e| e.to_string())
    }

    /// Download `url` into `to` with Android's own HTTP (it follows GitHub's redirect to its file
    /// host, and brings its own certificates); `progress` gets the bytes so far.
    pub fn fetch(url: &str, to: &Path, progress: &dyn Fn(u64)) -> Result<(), String> {
        let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
        with_env(|env, _| {
            let u = env.new_string(url)?;
            let jurl = env.new_object("java/net/URL", "(Ljava/lang/String;)V", &[JValue::Object(&u)])?;
            let conn = env.call_method(&jurl, "openConnection", "()Ljava/net/URLConnection;", &[])?.l()?;
            env.call_method(&conn, "setConnectTimeout", "(I)V", &[JValue::Int(15_000)])?;
            env.call_method(&conn, "setReadTimeout", "(I)V", &[JValue::Int(30_000)])?;
            // Android's own name for itself tells the phone's model; the server needn't know
            let (k, v) = (env.new_string("User-Agent")?, env.new_string("KhaosMotion")?);
            env.call_method(&conn, "setRequestProperty", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&v)])?;
            let code = env.call_method(&conn, "getResponseCode", "()I", &[])?.i()?;
            if code / 100 != 2 {
                return Ok(Err(format!("the server answered {code}")));
            }
            let input = env.call_method(&conn, "getInputStream", "()Ljava/io/InputStream;", &[])?.l()?;
            let buf = env.new_byte_array(1 << 16)?;
            let mut chunk = vec![0i8; 1 << 16];
            let mut got = 0u64;
            loop {
                let n = env.call_method(&input, "read", "([B)I", &[JValue::Object(&buf)])?.i()?;
                if n < 0 {
                    break;
                }
                env.get_byte_array_region(&buf, 0, &mut chunk[..n as usize])?;
                let bytes: Vec<u8> = chunk[..n as usize].iter().map(|b| *b as u8).collect();
                if let Err(e) = file.write_all(&bytes) {
                    return Ok(Err(e.to_string()));
                }
                got += n as u64;
                progress(got);
            }
            env.call_method(&input, "close", "()V", &[])?;
            env.call_method(&conn, "disconnect", "()V", &[])?;
            Ok(Ok(()))
        })?
    }

    fn sdk(env: &mut JNIEnv) -> jni::errors::Result<i32> {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()
    }

    fn permissions(sdk: i32) -> &'static [&'static str] {
        match sdk {
            34.. => &["android.permission.READ_MEDIA_IMAGES", "android.permission.READ_MEDIA_VIDEO", "android.permission.READ_MEDIA_VISUAL_USER_SELECTED"],
            33 => &["android.permission.READ_MEDIA_IMAGES", "android.permission.READ_MEDIA_VIDEO"],
            _ => &["android.permission.READ_EXTERNAL_STORAGE"],
        }
    }

    /// Any of the photo permissions (Android 14+ "selected photos only" counts).
    pub fn granted() -> bool {
        with_env(|env, act| {
            let sdk = sdk(env)?;
            for p in permissions(sdk) {
                let s = env.new_string(p)?;
                if env.call_method(act, "checkSelfPermission", "(Ljava/lang/String;)I", &[JValue::Object(&s)])?.i()? == 0 {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .unwrap_or(false)
    }

    /// Shows the system's "Allow access to photos and videos" prompt; `granted` tells the answer.
    /// Open a web page in the phone's browser (an ACTION_VIEW intent).
    pub fn open_url(url: &str) {
        let r = with_env(|env, act| {
            let s = env.new_string(url)?;
            let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&s)])?.l()?;
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)])?;
            env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
            Ok(())
        });
        if let Err(e) = r {
            log::warn!("open {url}: {e}");
        }
    }

    pub fn request() {
        let r = with_env(|env, act| {
            let ps = permissions(sdk(env)?);
            let arr = env.new_object_array(ps.len() as i32, "java/lang/String", JObject::null())?;
            for (i, p) in ps.iter().enumerate() {
                let s = env.new_string(p)?;
                env.set_object_array_element(&arr, i as i32, s)?;
            }
            env.call_method(act, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&arr), JValue::Int(7)])?;
            Ok(())
        });
        if let Err(e) = r {
            log::warn!("permission request: {e}");
        }
    }

    fn resolver<'a>(env: &mut JNIEnv<'a>, act: &JObject) -> jni::errors::Result<JObject<'a>> {
        env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()
    }

    fn parse_uri<'a>(env: &mut JNIEnv<'a>, uri: &str) -> jni::errors::Result<JObject<'a>> {
        let s = env.new_string(uri)?;
        env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&s)])?.l()
    }

    pub fn list() -> Result<Vec<Item>, String> {
        with_env(|env, act| {
            let cr = resolver(env, act)?;
            let mut all: Vec<(i64, Item)> = Vec::new();
            for (video, cls) in [(false, "android/provider/MediaStore$Images$Media"), (true, "android/provider/MediaStore$Video$Media")] {
                let base = env.get_static_field(cls, "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()?;
                let cols = ["_id", "_display_name", "date_added", "duration"];
                let proj = env.new_object_array(cols.len() as i32, "java/lang/String", JObject::null())?;
                for (i, c) in cols.iter().enumerate() {
                    let s = env.new_string(c)?;
                    env.set_object_array_element(&proj, i as i32, s)?;
                }
                let order = env.new_string("date_added DESC")?;
                let null = JObject::null();
                let cursor = env
                    .call_method(&cr, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[JValue::Object(&base), JValue::Object(&proj), JValue::Object(&null), JValue::Object(&null), JValue::Object(&order)])?
                    .l()?;
                if cursor.is_null() {
                    continue;
                }
                let mut n = 0;
                while n < 400 && env.call_method(&cursor, "moveToNext", "()Z", &[])?.z()? {
                    n += 1;
                    let item = env.with_local_frame(16, |env| -> jni::errors::Result<(i64, Item)> {
                        let id = env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(0)])?.j()?;
                        let name_obj = env.call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(1)])?.l()?;
                        let name: String = if name_obj.is_null() { String::new() } else { env.get_string(&name_obj.into())?.into() };
                        let date = env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(2)])?.j()?;
                        let dur = env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(3)])?.j()?;
                        let uri = env.call_static_method("android/content/ContentUris", "withAppendedId", "(Landroid/net/Uri;J)Landroid/net/Uri;", &[JValue::Object(&base), JValue::Long(id)])?.l()?;
                        let s = env.call_method(&uri, "toString", "()Ljava/lang/String;", &[])?.l()?;
                        let uri: String = env.get_string(&s.into())?.into();
                        Ok((date, Item { uri, name, video, duration: dur as f64 / 1000.0 }))
                    })?;
                    all.push(item);
                }
                env.call_method(&cursor, "close", "()V", &[])?;
            }
            all.sort_by(|a, b| b.0.cmp(&a.0));
            Ok(all.into_iter().map(|a| a.1).collect())
        })
    }

    /// The system's own small picture of a photo or video (ContentResolver.loadThumbnail).
    pub fn thumb(uri: &str, _video: bool) -> Option<([usize; 2], Vec<u8>)> {
        with_env(|env, act| {
            env.with_local_frame(16, |env| {
                let cr = resolver(env, act)?;
                let u = parse_uri(env, uri)?;
                let size = env.new_object("android/util/Size", "(II)V", &[JValue::Int(256), JValue::Int(256)])?;
                let null = JObject::null();
                let bmp = env.call_method(&cr, "loadThumbnail", "(Landroid/net/Uri;Landroid/util/Size;Landroid/os/CancellationSignal;)Landroid/graphics/Bitmap;", &[JValue::Object(&u), JValue::Object(&size), JValue::Object(&null)])?.l()?;
                let argb = env.get_static_field("android/graphics/Bitmap$Config", "ARGB_8888", "Landroid/graphics/Bitmap$Config;")?.l()?;
                let bmp2 = env.call_method(&bmp, "copy", "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;", &[JValue::Object(&argb), JValue::Bool(0)])?.l()?;
                let w = env.call_method(&bmp2, "getWidth", "()I", &[])?.i()? as usize;
                let h = env.call_method(&bmp2, "getHeight", "()I", &[])?.i()? as usize;
                let mut px = vec![0u8; w * h * 4];
                let buf = unsafe { env.new_direct_byte_buffer(px.as_mut_ptr(), px.len()) }?;
                env.call_method(&bmp2, "copyPixelsToBuffer", "(Ljava/nio/Buffer;)V", &[JValue::Object(&buf)])?;
                env.call_method(&bmp2, "recycle", "()V", &[])?;
                env.call_method(&bmp, "recycle", "()V", &[])?;
                Ok(([w, h], px))
            })
        })
        .ok()
    }

    /// Copy the picked file into the app's folder.
    pub fn copy(uri: &str, to: &Path) -> Result<(), String> {
        let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
        with_env(|env, act| {
            let cr = resolver(env, act)?;
            let u = parse_uri(env, uri)?;
            let input = env.call_method(&cr, "openInputStream", "(Landroid/net/Uri;)Ljava/io/InputStream;", &[JValue::Object(&u)])?.l()?;
            let chunk = env.new_byte_array(1 << 20)?;
            let mut tmp = vec![0i8; 1 << 20];
            loop {
                let n = env.call_method(&input, "read", "([B)I", &[JValue::Object(&chunk)])?.i()?;
                if n < 0 {
                    break;
                }
                env.get_byte_array_region(&chunk, 0, &mut tmp[..n as usize])?;
                let bytes: &[u8] = unsafe { std::slice::from_raw_parts(tmp.as_ptr().cast(), n as usize) };
                if file.write_all(bytes).is_err() {
                    break;
                }
            }
            env.call_method(&input, "close", "()V", &[])?;
            Ok(())
        })
    }

    /// Put a finished export in the phone's gallery: a new MediaStore entry in `folder` (like
    /// "Movies/Khaos Motion"), the file's bytes copied in, then shown. Returns where it went.
    pub fn publish(path: &Path, mime: &str, folder: &str) -> Result<String, String> {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("export").to_owned();
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        with_env(|env, act| {
            if sdk(env)? < 29 {
                // no RELATIVE_PATH before Android 10: the file stays in the app's folder
                return Ok(path.display().to_string());
            }
            let cr = resolver(env, act)?;
            let values = env.new_object("android/content/ContentValues", "()V", &[])?;
            let put = |env: &mut JNIEnv, k: &str, v: &str| -> jni::errors::Result<()> {
                let (k, v) = (env.new_string(k)?, env.new_string(v)?);
                env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&v)])?;
                Ok(())
            };
            let put_int = |env: &mut JNIEnv, k: &str, v: i32| -> jni::errors::Result<()> {
                let k = env.new_string(k)?;
                let v = env.call_static_method("java/lang/Integer", "valueOf", "(I)Ljava/lang/Integer;", &[JValue::Int(v)])?.l()?;
                env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/Integer;)V", &[JValue::Object(&k), JValue::Object(&v)])?;
                Ok(())
            };
            put(env, "_display_name", &name)?;
            put(env, "mime_type", mime)?;
            put(env, "relative_path", folder)?;
            put_int(env, "is_pending", 1)?;
            let table = parse_uri(env, if mime.starts_with("video/") { "content://media/external/video/media" } else { "content://media/external/images/media" })?;
            let uri = env.call_method(&cr, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[JValue::Object(&table), JValue::Object(&values)])?.l()?;
            if uri.is_null() {
                return Ok(path.display().to_string());
            }
            let out = env.call_method(&cr, "openOutputStream", "(Landroid/net/Uri;)Ljava/io/OutputStream;", &[JValue::Object(&uri)])?.l()?;
            for chunk in bytes.chunks(1 << 20) {
                let arr = env.byte_array_from_slice(chunk)?;
                env.call_method(&out, "write", "([B)V", &[JValue::Object(&arr)])?;
                env.delete_local_ref(arr)?;
            }
            env.call_method(&out, "close", "()V", &[])?;
            env.call_method(&values, "clear", "()V", &[])?;
            put_int(env, "is_pending", 0)?;
            let none = JObject::null();
            env.call_method(&cr, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I", &[JValue::Object(&uri), JValue::Object(&values), JValue::Object(&none), JValue::Object(&none)])?;
            Ok(format!("{folder}/{name}"))
        })
    }
}

pub use platform::{granted, publish, request};
#[cfg(target_os = "android")]
pub use platform::{fetch, set_app};

/// Keep the phone's screen from going dark while the app is in front (nothing to do on the PC).
pub fn keep_screen_on(on: bool) {
    #[cfg(target_os = "android")]
    platform::keep_screen_on(on);
    #[cfg(not(target_os = "android"))]
    let _ = on;
}

/// Put the app away, as Back does on a phone's first screen (it stays ready where it was).
pub fn leave(ctx: &egui::Context) {
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        platform::leave();
    }
    #[cfg(not(target_os = "android"))]
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
}

/// Open a web page: the phone's browser on Android, the system's elsewhere.
pub fn open_url(ctx: &egui::Context, url: &str) {
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        platform::open_url(url);
    }
    #[cfg(not(target_os = "android"))]
    ctx.open_url(egui::OpenUrl::new_tab(url));
}
use platform::copy;
pub(crate) use platform::{list, thumb};

fn copy_in(item: &Item, dir: &Path) -> Result<PathBuf, String> {
    let to = dest(item, dir);
    std::fs::create_dir_all(to.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
    match copy(&item.uri, &to) {
        Ok(()) if std::fs::metadata(&to).is_ok_and(|m| m.len() > 0) => Ok(to),
        Ok(()) => {
            let _ = std::fs::remove_file(&to);
            Err("the file is empty".into())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&to);
            Err(e)
        }
    }
}
