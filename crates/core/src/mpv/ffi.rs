use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{env, ptr, slice};

use jfc_text::t;
use libloading::Library;
use serde_json::{Map, Number, Value};

use super::{Error, SubtitlePicture};

pub const FORMAT_NONE: c_int = 0;
pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;
pub const FORMAT_NODE: c_int = 6;
const FORMAT_NODE_ARRAY: c_int = 7;
const FORMAT_NODE_MAP: c_int = 8;
const FORMAT_BYTE_ARRAY: c_int = 9;

pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_LOG_MESSAGE: c_int = 2;
pub const EVENT_GET_PROPERTY_REPLY: c_int = 3;
pub const EVENT_SET_PROPERTY_REPLY: c_int = 4;
pub const EVENT_COMMAND_REPLY: c_int = 5;
pub const EVENT_START_FILE: c_int = 6;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_SEEK: c_int = 20;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_FILE_EOF: c_int = 0;
pub const END_FILE_ERROR: c_int = 4;

pub const ERROR_VO_INIT_FAILED: c_int = -15;
pub const ERROR_NOTHING_TO_PLAY: c_int = -16;
pub const ERROR_GENERIC: c_int = -20;

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union NodeValue {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double: f64,
    list: *mut NodeList,
    bytes: *mut ByteArray,
}

#[repr(C)]
struct ByteArray {
    data: *const u8,
    size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Node {
    value: NodeValue,
    format: c_int,
}

#[repr(C)]
pub struct NodeList {
    count: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}

#[repr(C)]
pub struct RawEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventEndFile {
    pub reason: c_int,
    pub error: c_int,
}

#[repr(C)]
pub struct EventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

macro_rules! api {
    ($api:ident; $($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub struct $api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl $api {
            pub unsafe fn read(library: &Library) -> Result<Self, libloading::Error> {
                unsafe { Ok(Self { $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())?,)* }) }
            }
        }
    };
}

#[repr(C)]
pub struct RenderParam(pub c_int, pub *mut c_void);

api! {
    Api;
    mpv_render_context_create: fn(*mut *mut c_void,*mut Handle,*mut RenderParam)->c_int;
    mpv_render_context_set_update_callback: fn(*mut c_void,Option<unsafe extern "C" fn(*mut c_void)>,*mut c_void);
    mpv_render_context_update: fn(*mut c_void)->u64;
    mpv_render_context_render: fn(*mut c_void,*mut RenderParam)->c_int;
    mpv_render_context_free: fn(*mut c_void);
    mpv_client_api_version: fn() -> c_ulong;
    mpv_error_string: fn(c_int) -> *const c_char;
    mpv_create: fn() -> *mut Handle;
    mpv_initialize: fn(*mut Handle) -> c_int;
    mpv_terminate_destroy: fn(*mut Handle);
    mpv_set_option_string: fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    mpv_command_async: fn(*mut Handle, u64, *const *const c_char) -> c_int;
    mpv_command_node_async: fn(*mut Handle, u64, *mut Node) -> c_int;
    mpv_set_property_async: fn(*mut Handle, u64, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_get_property_async: fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    mpv_observe_property: fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    mpv_request_log_messages: fn(*mut Handle, *const c_char) -> c_int;
    mpv_wait_event: fn(*mut Handle, f64) -> *mut RawEvent;
}

pub fn text(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

pub unsafe fn string(value: *const c_char) -> String {
    if value.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned()
}

pub unsafe fn read(format: c_int, data: *const c_void) -> Value {
    if data.is_null() {
        return Value::Null;
    }
    unsafe {
        match format {
            FORMAT_STRING => Value::String(string(*data.cast::<*const c_char>())),
            FORMAT_FLAG => Value::Bool(*data.cast::<c_int>() != 0),
            FORMAT_INT64 => Value::from(*data.cast::<i64>()),
            FORMAT_DOUBLE => Number::from_f64(*data.cast::<f64>()).map_or(Value::Null, Value::Number),
            FORMAT_NODE => {
                let node = &*data.cast::<Node>();
                match node.format {
                    FORMAT_NODE_ARRAY | FORMAT_NODE_MAP => {
                        let Some(list) = node.value.list.as_ref().filter(|list| list.count > 0) else {
                            return if node.format == FORMAT_NODE_MAP {
                                Value::Object(Map::new())
                            } else {
                                Value::Array(Vec::new())
                            };
                        };
                        let values = slice::from_raw_parts(list.values, list.count as usize);
                        let values = values
                            .iter()
                            .map(|value| read(FORMAT_NODE, ptr::from_ref(value).cast()));
                        if node.format == FORMAT_NODE_ARRAY {
                            return Value::Array(values.collect());
                        }
                        let keys = slice::from_raw_parts(list.keys, list.count as usize);
                        Value::Object(keys.iter().map(|key| string(*key)).zip(values).collect())
                    }
                    format => read(format, ptr::from_ref(&node.value).cast()),
                }
            }
            _ => Value::Null,
        }
    }
}

/// Reads what the command `sub-image` returns.
pub unsafe fn pictures(node: &Node) -> Vec<SubtitlePicture> {
    unsafe fn fields(node: &Node) -> &[Node] {
        if !matches!(node.format, FORMAT_NODE_ARRAY | FORMAT_NODE_MAP) {
            return &[];
        }
        let list = unsafe { node.value.list.as_ref() }.filter(|list| list.count > 0);
        list.map_or(&[], |list| unsafe {
            slice::from_raw_parts(list.values, list.count as usize)
        })
    }
    let picture = |node: &Node| unsafe {
        let numbers = read(FORMAT_NODE, ptr::from_ref(node).cast());
        let number = |name: &str| numbers[name].as_i64().and_then(|n| i32::try_from(n).ok());
        let bytes = fields(node).iter().find(|field| field.format == FORMAT_BYTE_ARRAY)?;
        let bytes = bytes.value.bytes.as_ref()?;
        Some(SubtitlePicture {
            left: number("x")?,
            top: number("y")?,
            shown_width: number("dw")?,
            shown_height: number("dh")?,
            width: number("w")?.try_into().ok()?,
            height: number("h")?.try_into().ok()?,
            pixels: slice::from_raw_parts(bytes.data, bytes.size).to_vec(),
        })
    };
    unsafe { fields(node) }.iter().filter_map(picture).collect()
}

#[derive(Default)]
pub struct Arena {
    strings: Vec<CString>,
    nodes: Vec<Vec<Node>>,
    keys: Vec<Vec<*mut c_char>>,
    #[expect(clippy::vec_box, reason = "nodes hold pointers to the lists")]
    lists: Vec<Box<NodeList>>,
}

impl Arena {
    fn string(&mut self, value: &str) -> *mut c_char {
        self.strings.push(text(value));
        self.strings.last().map_or(ptr::null_mut(), |s| s.as_ptr().cast_mut())
    }

    pub fn node(&mut self, value: &Value) -> Node {
        match value {
            Value::Null => Node {
                value: NodeValue { int64: 0 },
                format: FORMAT_NONE,
            },
            Value::Bool(flag) => Node {
                value: NodeValue {
                    flag: c_int::from(*flag),
                },
                format: FORMAT_FLAG,
            },
            Value::Number(number) => match number.as_i64() {
                Some(int64) => Node {
                    value: NodeValue { int64 },
                    format: FORMAT_INT64,
                },
                None => Node {
                    value: NodeValue {
                        double: number.as_f64().unwrap_or_default(),
                    },
                    format: FORMAT_DOUBLE,
                },
            },
            Value::String(string) => Node {
                value: NodeValue {
                    string: self.string(string),
                },
                format: FORMAT_STRING,
            },
            Value::Array(values) => {
                let nodes = values.iter().map(|value| self.node(value)).collect();
                self.list(nodes, Vec::new(), FORMAT_NODE_ARRAY)
            }
            Value::Object(fields) => {
                let keys = fields.keys().map(|key| self.string(key)).collect();
                let nodes = fields.values().map(|value| self.node(value)).collect();
                self.list(nodes, keys, FORMAT_NODE_MAP)
            }
        }
    }

    fn list(&mut self, mut nodes: Vec<Node>, mut keys: Vec<*mut c_char>, format: c_int) -> Node {
        let mut list = Box::new(NodeList {
            count: nodes.len() as c_int,
            values: nodes.as_mut_ptr(),
            keys: keys.as_mut_ptr(),
        });
        let value = NodeValue { list: &raw mut *list };
        self.nodes.push(nodes);
        self.keys.push(keys);
        self.lists.push(list);
        Node { value, format }
    }
}

const NAMES: &[&str] = if cfg!(windows) {
    &["libmpv-2.dll", "mpv-2.dll"]
} else if cfg!(target_os = "macos") {
    &["libmpv.2.dylib", "libmpv.dylib"]
} else {
    &["libmpv.so.2", "libmpv.so"]
};

fn candidates() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .into_iter()
        .collect();
    let mut files = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(contents) = folders.first().and_then(|dir| dir.parent()) {
        files.push(contents.join("Frameworks/libmpv.2.dylib"));
    }
    if let Some(chosen) = env::var_os("JELLYFIN_CLIENT_MPV").map(PathBuf::from) {
        if chosen.is_file() {
            files.push(chosen)
        } else {
            folders.push(chosen)
        }
    }
    folders.extend(env::var_os("PATH").iter().flat_map(env::split_paths));
    if cfg!(windows) {
        folders.push(PathBuf::from(r"C:\Program Files\Jellyfin\Jellyfin Media Player"));
    } else {
        folders.extend(
            [
                "/usr/lib",
                "/usr/lib64",
                "/usr/lib/x86_64-linux-gnu",
                "/opt/homebrew/lib",
                "/usr/local/lib",
                "/usr/lib/aarch64-linux-gnu",
                "/lib/x86_64-linux-gnu",
            ]
            .map(PathBuf::from),
        );
    }
    let found = folders
        .iter()
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| NAMES.iter().map(|name| folder.join(name)))
        .filter(|file| file.is_file());
    if cfg!(target_os = "android") {
        files.push(PathBuf::from("libmpv.so"));
    }
    let own = found
        .clone()
        .take_while(|file| Some(file.parent()) == folders.first().map(|own| Some(own.as_path())));
    own.chain(files).chain(found.clone()).collect()
}

pub fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let mut failure = None;
    for path in candidates() {
        #[cfg(windows)]
        let library = {
            use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
            unsafe { Library::load_with_flags(&path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Into::into)
        };
        #[cfg(not(windows))]
        let library = unsafe { Library::new(&path) };
        match library.and_then(|library: Library| unsafe { Api::read(&library) }.map(|api| (library, api))) {
            Ok((library, api)) => {
                let version = unsafe { (api.mpv_client_api_version)() } >> 16;
                if version == 2 {
                    std::mem::forget(library);
                    return Ok(API.get_or_init(|| api));
                }
                failure = Some(t!(
                    "%{path} has the unsupported version %{version}",
                    path = path.display(),
                    version = version
                ));
            }
            Err(error) => failure = Some(format!("{}: {error}", path.display())),
        }
    }
    Err(failure.map_or(Error::Missing, Error::Unusable))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn nodes_survive_a_round_trip() {
        let value = json!({ "name": "loadfile", "list": ["a", 1, 2.5, true, null, [], {}], "map": { "start": "1" } });
        let mut arena = Arena::default();
        let node = arena.node(&value);
        assert_eq!(unsafe { read(FORMAT_NODE, ptr::from_ref(&node).cast()) }, value);
    }

    #[test]
    fn subtitle_pictures_keep_their_place_and_pixels() {
        let mut arena = Arena::default();
        let mut bytes = ByteArray {
            data: [1, 2, 3, 4, 5, 6, 7, 8].as_ptr(),
            size: 8,
        };
        let place = json!({ "x": -4, "y": 900, "dw": 20, "dh": 10, "w": 2, "h": 1 });
        let mut fields: Vec<_> = place.as_object().unwrap().values().map(|n| arena.node(n)).collect();
        let mut keys: Vec<_> = place.as_object().unwrap().keys().map(|key| arena.string(key)).collect();
        fields.push(Node {
            value: NodeValue { bytes: &raw mut bytes },
            format: FORMAT_BYTE_ARRAY,
        });
        keys.push(arena.string("data"));
        let picture = arena.list(fields, keys, FORMAT_NODE_MAP);
        let without_pixels = arena.node(&place);
        let list = arena.list(vec![picture, without_pixels], Vec::new(), FORMAT_NODE_ARRAY);
        let expected = SubtitlePicture {
            left: -4,
            top: 900,
            shown_width: 20,
            shown_height: 10,
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        assert_eq!(unsafe { pictures(&list) }, [expected]);
        assert!(unsafe { pictures(&arena.node(&json!([]))) }.is_empty());
    }
}
