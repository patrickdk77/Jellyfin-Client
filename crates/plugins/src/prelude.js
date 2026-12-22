const native = globalThis.__native;
delete globalThis.__native;
delete globalThis.FinalizationRegistry;
delete globalThis.Atomics;

const { parse, stringify } = JSON;
const call = (op, args) => {
    const result = native.call(stringify({ op, args }));
    return result === undefined ? undefined : parse(result);
};
const whole = (value, name) => {
    const number = Math.round(Number(value));
    if (!Number.isFinite(number)) throw new TypeError(`${name} must be a number`);
    return number;
};
const show = value => {
    if (typeof value === "string") return value;
    if (value instanceof Error) return `${value.name}: ${value.message}\n${value.stack ?? ""}`.trim();
    try {
        return stringify(value) ?? String(value);
    } catch {
        return String(value);
    }
};
const report = error => call("error", { message: show(error) });
const needFunction = (value, name) => {
    if (typeof value !== "function") throw new TypeError(`${name} must be a function`);
    return value;
};

let nextId = 0;
const handlers = new Map();
const entries = new Map();
const listeners = new Map();
const timers = new Map();
const requests = new Map();

const request = (op, args) =>
    new Promise((resolve, reject) => {
        const id = ++nextId;
        call(op, { id, ...args });
        requests.set(id, { resolve, reject });
    });

const HANDLERS = ["onClick", "onHover", "onChange", "onKey"];
const TEXTS = ["id", "text", "icon", "navigate", "itemId"];
const free = ids => ids?.forEach(id => handlers.delete(id));
const bind = (ids, fn, name) => {
    if (fn == null) return undefined;
    const id = ++nextId;
    handlers.set(id, needFunction(fn, name));
    ids.push(id);
    return id;
};
const strings = (source, rename = key => key) => {
    const result = {};
    for (const [key, value] of Object.entries(source ?? {}))
        if (value != null && value !== false) result[rename(key)] = String(value);
    return result;
};
const kebab = key => (key.startsWith("--") ? key : key.replace(/[A-Z]/g, letter => `-${letter.toLowerCase()}`));

function buildTree(root, ids) {
    let count = 0;
    const walk = (node, depth) => {
        if (depth > 32) throw new RangeError("A UI tree can be at most 32 levels deep");
        if (++count > 2000) throw new RangeError("A UI tree can have at most 2000 nodes");
        if (typeof node !== "object") return { tag: "#text", text: String(node) };
        const result = { tag: String(node.tag ?? "div") };
        for (const key of TEXTS) if (node[key] != null) result[key] = String(node[key]);
        for (const key of HANDLERS) result[key] = bind(ids, node[key], key);
        const names = node.class ?? node.className;
        if (names) result.class = Array.isArray(names) ? names.filter(Boolean).join(" ") : String(names);
        if (node.image) result.image = node.image;
        if (node.attrs) result.attrs = strings(node.attrs);
        if (node.style) result.style = strings(node.style, kebab);
        const children = [node.children ?? []].flat(16).filter(child => child != null && typeof child !== "boolean");
        if (children.length) result.children = children.map(child => walk(child, depth + 1));
        return result;
    };
    const wrap = Array.isArray(root) ? { tag: "div", children: root } : root;
    return wrap == null || wrap === false ? null : walk(wrap, 1);
}

function withTree(root, send) {
    const ids = [];
    try {
        send(buildTree(root, ids));
        return ids;
    } catch (error) {
        free(ids);
        throw error;
    }
}

const setTree = (entry, key, root, send) => {
    const ids = withTree(root, send);
    free(entry.trees.get(key));
    if (ids.length) entry.trees.set(key, ids);
    else entry.trees.delete(key);
};

function register(item, options = {}) {
    const id = ++nextId;
    const entry = { ask: options.ask, trees: new Map() };
    const own = [];
    const view = value =>
        Array.isArray(value) && !value.some(entry => entry?.tag) ? { items: value } : null;
    try {
        for (const [key, fn] of Object.entries(options.handlers ?? {})) item[key] = bind(own, fn, key);
        if ("node" in options)
            setTree(entry, "", options.node, node => {
                if (!node) throw new TypeError("A UI node is required");
                call("register", { id, item: { ...item, node } });
            });
        else call("register", { id, item });
    } catch (error) {
        free(own);
        throw error;
    }
    entries.set(id, entry);
    const handle = {
        update(value) {
            if (!entries.has(id)) return;
            if (item.kind === "style") return call("update", { id, view: { css: String(value) } });
            const items = view(value);
            setTree(entry, "", items ? null : value, node => {
                if (!items && !node) throw new TypeError("A UI node is required");
                call("update", { id, view: items ?? { node } });
            });
        },
        refresh() {
            if (entries.has(id)) call("refresh", { id });
        },
        remove() {
            if (!entries.delete(id)) return;
            free(own);
            entry.trees.forEach(free);
            call("remove", { id });
        },
    };
    entry.render = value => {
        const items = view(value);
        setTree(entry, "", items ? null : value, node =>
            call("rendered", { id, view: items ?? (node ? { node } : null) }),
        );
    };
    entry.handle = handle;
    return handle;
}

const answer = (id, input, reply) => {
    const entry = entries.get(id);
    if (!entry?.ask) return reply(undefined, entry);
    (async () => {
        let value;
        try {
            value = await entry.ask(input, entry.handle);
        } catch (error) {
            report(error);
        }
        if (!entries.has(id)) return reply(undefined);
        try {
            reply(value, entry);
        } catch (error) {
            report(error);
            reply(undefined, entry);
        }
    })();
};

const emit = (name, data) => {
    for (const { cb } of [...(listeners.get(name) ?? [])]) {
        try {
            const result = cb(data);
            if (typeof result?.catch === "function") result.catch(report);
        } catch (error) {
            report(error);
        }
    }
};

native.dispatch = (kind, id, json) => {
    const data = parse(json);
    switch (kind) {
        case "event":
            return emit(data.name, data.data);
        case "timer": {
            const timer = timers.get(id);
            if (!timer) return;
            if (!timer.repeat) timers.delete(id);
            return void timer.fn(...timer.args);
        }
        case "resolve":
        case "reject": {
            const pending = requests.get(id);
            requests.delete(id);
            return pending?.[kind](kind === "reject" ? new Error(data) : (data ?? undefined));
        }
        case "invoke": {
            const result = handlers.get(id)?.(data);
            if (typeof result?.catch === "function") result.catch(report);
            return;
        }
        case "decorate":
            return answer(id, data, (value, entry) => {
                if (!entry) return;
                setTree(entry, data.key, value, node => call("decorated", { id, key: data.key, node }));
            });
        case "release": {
            const trees = entries.get(id)?.trees;
            free(trees?.get(data));
            return void trees?.delete(data);
        }
        case "render":
            return answer(id, data, (value, entry) => entry?.render(value));
        case "menu":
            return answer(id, data, value => call("menuVisible", { id, itemId: String(data.Id), visible: !!value }));
        case "filter":
            return answer(id, data.data, value => call("filtered", { run: data.run, data: value }));
    }
};
native.handlers = () => handlers.size;

export function h(tag, props, ...children) {
    if (typeof tag === "function") return tag({ ...props, children });
    const node = { tag, attrs: {} };
    for (const [key, value] of Object.entries(props ?? {})) {
        if (key === "attrs") Object.assign(node.attrs, value);
        else if (["class", "className", "image", "style", "children", ...TEXTS, ...HANDLERS].includes(key)) node[key] = value;
        else if (key !== "key") node.attrs[key] = value;
    }
    if (children.length) node.children = children;
    return node;
}
h.Fragment = ({ children }) => children;

const on = (event, cb) => {
    const listener = { cb: needFunction(cb, "The event callback") };
    if (!listeners.has(event)) {
        call("listen", { event, on: true });
        listeners.set(event, new Set());
    }
    listeners.get(event).add(listener);
    return () => {
        const active = listeners.get(event);
        if (!active?.delete(listener) || active.size) return;
        listeners.delete(event);
        call("listen", { event, on: false });
    };
};

const startTimer = (fn, ms, repeat, args) => {
    const id = ++nextId;
    const delay = Math.min(Math.max(Number(ms) || 0, repeat ? 10 : 0), 2 ** 31);
    call("timer", { id, ms: Math.round(delay), repeat });
    timers.set(id, { fn: needFunction(fn, "The timer callback"), repeat, args });
    return id;
};
const clearTimer = id => {
    if (timers.delete(id)) call("clearTimer", { id });
};
const clock = {
    setTimeout: (fn, ms, ...args) => startTimer(fn, ms, false, args),
    setInterval: (fn, ms, ...args) => startTimer(fn, ms, true, args),
    clearTimeout: clearTimer,
    clearInterval: clearTimer,
    sleep: ms => new Promise(resolve => startTimer(resolve, ms, false, [])),
};

class Params {
    #pairs = [];
    #changed;
    constructor(init = "", changed) {
        this.#changed = changed;
        if (typeof init === "string") {
            const plain = text => {
                const spaced = text.replaceAll("+", " ");
                try {
                    return decodeURIComponent(spaced);
                } catch {
                    return spaced;
                }
            };
            for (const part of init.replace(/^\?/, "").split("&").filter(Boolean)) {
                const at = part.indexOf("=");
                this.#pairs.push(at < 0 ? [plain(part), ""] : [plain(part.slice(0, at)), plain(part.slice(at + 1))]);
            }
        } else {
            const source = typeof init[Symbol.iterator] === "function" ? init : Object.entries(init);
            for (const [key, value] of source) if (value !== undefined) this.#pairs.push([String(key), String(value)]);
        }
    }
    get size() {
        return this.#pairs.length;
    }
    get(key) {
        return this.#pairs.find(pair => pair[0] === key)?.[1] ?? null;
    }
    getAll(key) {
        return this.#pairs.filter(pair => pair[0] === key).map(pair => pair[1]);
    }
    has(key) {
        return this.#pairs.some(pair => pair[0] === key);
    }
    set(key, value) {
        const found = this.#pairs.find(pair => pair[0] === key);
        if (!found) return this.append(key, value);
        found[1] = String(value);
        this.#pairs = this.#pairs.filter(pair => pair === found || pair[0] !== key);
        this.#changed?.(this);
    }
    append(key, value) {
        this.#pairs.push([String(key), String(value)]);
        this.#changed?.(this);
    }
    delete(key) {
        this.#pairs = this.#pairs.filter(pair => pair[0] !== key);
        this.#changed?.(this);
    }
    sort() {
        this.#pairs.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
        this.#changed?.(this);
    }
    forEach(fn) {
        for (const [key, value] of this) fn(value, key, this);
    }
    *keys() {
        for (const pair of this.#pairs) yield pair[0];
    }
    *values() {
        for (const pair of this.#pairs) yield pair[1];
    }
    *entries() {
        for (const pair of this.#pairs) yield [...pair];
    }
    [Symbol.iterator]() {
        return this.entries();
    }
    toString() {
        const encode = text => encodeURIComponent(text).replaceAll("%20", "+");
        return this.#pairs.map(pair => pair.map(encode).join("=")).join("&");
    }
}

class Link {
    #parts;
    #params;
    constructor(href, base) {
        this.#parts = call("url", { href: String(href), base: base === undefined ? undefined : String(base) });
    }
    #set(name, value) {
        this.#parts = call("url", { href: this.#parts.href, set: [name, String(value)] });
    }
    static canParse(href, base) {
        try {
            return !!new Link(href, base);
        } catch {
            return false;
        }
    }
    static {
        for (const name of ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"])
            Object.defineProperty(this.prototype, name, {
                get() {
                    return this.#parts[name];
                },
                set(value) {
                    this.#set(name, value);
                    if (name === "search" || name === "href") this.#params = undefined;
                },
            });
    }
    get origin() {
        return this.#parts.origin;
    }
    get searchParams() {
        return (this.#params ??= new Params(this.#parts.search, params => this.#set("search", params)));
    }
    toString() {
        return this.#parts.href;
    }
    toJSON() {
        return this.#parts.href;
    }
}

const bytesOf = data => {
    if (typeof data === "string") return native.encode(data);
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice();
    throw new TypeError("Expected a string or bytes");
};
const digest = (algorithm, data, { key, encoding = "hex" } = {}) =>
    native.hash(algorithm, bytesOf(data), key === undefined ? undefined : bytesOf(key), encoding);

const clone = (value, seen) => {
    if (typeof value === "function" || typeof value === "symbol") throw new TypeError("This value cannot be cloned");
    if (value === null || typeof value !== "object") return value;
    if (seen.has(value)) return seen.get(value);
    const keep = copy => (seen.set(value, copy), copy);
    if (value instanceof Date) return keep(new Date(value));
    if (value instanceof RegExp) return keep(new RegExp(value));
    if (value instanceof ArrayBuffer || (ArrayBuffer.isView(value) && value.slice)) return keep(value.slice());
    if (value instanceof Map) {
        const copy = keep(new Map());
        for (const [key, item] of value) copy.set(clone(key, seen), clone(item, seen));
        return copy;
    }
    if (value instanceof Set) {
        const copy = keep(new Set());
        for (const item of value) copy.add(clone(item, seen));
        return copy;
    }
    if (value instanceof Error) return keep(Object.assign(new Error(value.message), { name: value.name }));
    const copy = keep(Array.isArray(value) ? new Array(value.length) : {});
    for (const key of Object.keys(value)) copy[key] = clone(value[key], seen);
    return copy;
};

const pairs = query => {
    const source = query instanceof Params ? query : Object.entries(query ?? {});
    return [...source].filter(pair => pair[1] != null).map(([key, value]) => [key, String(value)]);
};
const rest = method => (path, { query, body } = {}) =>
    request("api", { method, path: String(path), query: pairs(query), body });

export const api = {
    get: rest("GET"),
    post: rest("POST"),
    delete: rest("DELETE"),
    imageUrl(itemId, type = "Primary", options) {
        const base = call("session").server?.url.replace(/\/+$/, "");
        if (!base) throw new Error("No server is connected yet. Wait for the ready event.");
        const query = new Params(options ?? {}).toString();
        const path = `${encodeURIComponent(itemId)}/Images/${String(type).split("/").map(encodeURIComponent).join("/")}`;
        return `${base}/Items/${path}${query && `?${query}`}`;
    },
};

export const http = {
    async fetch(url, { method = "GET", headers, body, timeoutMs = 15000 } = {}) {
        const sent = strings(headers);
        const typed = Object.keys(sent).some(name => name.toLowerCase() === "content-type");
        let type;
        if (body instanceof Params) type = "application/x-www-form-urlencoded";
        else if (body != null && typeof body === "object") {
            type = "application/json";
            body = stringify(body);
        }
        if (type && !typed) sent["Content-Type"] = type;
        const { status, headers: received, body: text } = await request("fetch", {
            url: String(url),
            method: String(method).toUpperCase(),
            headers: Object.entries(sent),
            body: body == null ? undefined : String(body),
            timeoutMs: whole(timeoutMs, "timeoutMs"),
        });
        return {
            status,
            ok: status >= 200 && status < 300,
            headers: { ...received, get: name => received[String(name).toLowerCase()] ?? null },
            text: async () => text,
            json: async () => parse(text),
        };
    },
};

const control = (type, fields) => void call("control", { type, ...fields });
export const player = {
    get state() {
        return call("player");
    },
    play(itemId, { startMs, queue, ...options } = {}) {
        const start = startMs === undefined ? undefined : Math.max(0, whole(startMs, "startMs"));
        control("play", { itemId: String(itemId), startMs: start, queue: queue?.map(String), ...options });
    },
    pause: () => control("pause"),
    resume: () => control("resume"),
    toggle: () => control("toggle"),
    stop: () => control("stop"),
    next: () => control("next"),
    previous: () => control("previous"),
    seek: ms => control("seek", { ms: Math.max(0, whole(ms, "The position")) }),
    seekBy: ms => control("seekBy", { ms: whole(ms, "The offset") }),
    setVolume: volume => control("setVolume", { volume: Number(volume) }),
    setRate: rate => control("setRate", { rate: Number(rate) }),
    setAudioTrack: index => control("setAudioTrack", { index }),
    setSubtitleTrack: index => control("setSubtitleTrack", { index }),
    setProperty: (name, value) => control("setProperty", { name: name === "video-aspect" ? "video-aspect-override" : name, value }),
    setSkipSegments: segments =>
        control("setSkipSegments", {
            segments: segments.map(({ startMs, endMs, type = "skip", label, auto = false }) => ({
                startMs: Math.max(0, whole(startMs, "startMs")),
                endMs: Math.max(0, whole(endMs, "endMs")),
                type,
                label,
                auto,
            })),
        }),
    queue: () => request("queue"),
};

export const ui = {
    h,
    get route() {
        return call("route");
    },
    insert: (selector, position, node) => register({ kind: "insert", selector, position }, { node }),
    decorate: (selector, fn, { position = "append", key } = {}) =>
        register({ kind: "decorate", selector, position, key }, { ask: needFunction(fn, "The decorator") }),
    listen: (selector, { onClick, onHover }) =>
        register({ kind: "listen", selector }, { handlers: { onClick, onHover } }),
    hide: selector => register({ kind: "hide", selector }),
    addClass: (selector, name) => register({ kind: "class", selector, class: name }),
    homeSection: ({ id, title, position, items, render }) =>
        register({ kind: "homeSection", name: id, title, position, items, render: !!render }, { ask: render }),
    page: ({ route, title, render }) =>
        register({ kind: "page", route, title }, { ask: needFunction(render, "render") }),
    navItem: ({ title, icon, route }) => register({ kind: "navItem", title, icon, route }),
    menuItem: ({ where, title, icon, when, onClick }) => {
        const conditional = typeof when === "function";
        return register(
            { kind: "menuItem", place: where, title, icon, types: conditional ? undefined : when?.types, conditional },
            { ask: conditional ? when : undefined, handlers: { onClick: needFunction(onClick, "onClick") } },
        );
    },
    overlay: ({ effect, density = 1 }) => register({ kind: "overlay", effect, density }),
    toast: (text, { tone = "info" } = {}) => call("toast", { text: String(text), tone }),
    navigate: route => call("navigate", { route: String(route) }),
    async dialog({ title, body, buttons = [{ id: "ok", label: "OK", primary: true }] }) {
        let answered;
        const text = typeof body === "string" ? body : undefined;
        const ids = withTree(text === undefined ? body : null, node => {
            answered = request("dialog", { title, text, body: node, buttons });
            answered.catch(() => {});
        });
        try {
            return (await answered) ?? null;
        } finally {
            free(ids);
        }
    },
};

export const styles = {
    add: css => register({ kind: "style", css: String(css) }),
    token: name => call("token", { name }) ?? null,
};
export const data = {
    filter: (name, fn) => register({ kind: "filter", name }, { ask: needFunction(fn, "The filter") }),
};
export const settings = {
    get: key => call("settings")[key],
    all: () => call("settings"),
    set: (key, value) => call("setSetting", { key, value }),
    onChange: (key, cb) =>
        typeof key === "function"
            ? on("settings.changed", key)
            : on("settings.changed", change => change.key === key && cb(change.value)),
};
export const storage = {
    get: (key, fallback) => call("storageGet", { key: String(key) }) ?? fallback,
    set: (key, value) =>
        value === undefined ? storage.delete(key) : call("storageSet", { key: String(key), value }),
    delete: key => call("storageDelete", { key: String(key) }),
    keys: () => call("storageKeys"),
};
export const keys = {
    bind: (combo, label, cb) =>
        register({ kind: "key", combo, label }, { handlers: { onPress: needFunction(cb, "The key callback") } }),
};
const logger = level => (...values) => call("log", { level, text: values.map(show).join(" ") });
export const log = Object.assign(logger("info"), {
    debug: logger("debug"),
    info: logger("info"),
    warn: logger("warn"),
    error: logger("error"),
});
export const discord = {
    setActivity: (activity, clientId) => call("discord", { clientId: String(clientId ?? ""), activity }),
};
export const crypto = {
    md5: (value, options) => digest("md5", value, options),
    sha1: (value, options) => digest("sha1", value, options),
    sha256: (value, options) => digest("sha256", value, options),
    hmac: (algorithm, key, value, options) => digest(algorithm, value, { ...options, key }),
};

export const notify = (title, body = "") => call("notify", { title: String(title), body: String(body) });
export { on, clock as timers };

export const jf = {
    on,
    api,
    http,
    player,
    ui,
    styles,
    data,
    settings,
    storage,
    keys,
    timers: clock,
    log,
    discord,
    crypto,
    h,
    notify,
    get user() {
        return call("session").user;
    },
    get server() {
        return call("session").server;
    },
    get plugin() {
        return call("plugin");
    },
    get appVersion() {
        return call("session").appVersion;
    },
};
export default jf;

const { sleep: _, ...globals } = clock;
Object.assign(globalThis, globals, {
    jf,
    h,
    URL: Link,
    URLSearchParams: Params,
    structuredClone: value => clone(value, new Map()),
    console: { log, debug: log.debug, info: log.info, warn: log.warn, error: log.error },
    TextEncoder: class {
        encoding = "utf-8";
        encode(text = "") {
            return native.encode(String(text));
        }
    },
    TextDecoder: class {
        encoding = "utf-8";
        decode(bytes) {
            return bytes === undefined ? "" : native.decode(bytesOf(bytes));
        }
    },
    crypto: {
        randomUUID() {
            const bytes = native.random(16);
            bytes[6] = (bytes[6] & 15) | 64;
            bytes[8] = (bytes[8] & 63) | 128;
            const hex = [...bytes].map(byte => byte.toString(16).padStart(2, "0")).join("");
            return hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, "$1-$2-$3-$4-$5");
        },
        getRandomValues(target) {
            new Uint8Array(target.buffer, target.byteOffset, target.byteLength).set(native.random(target.byteLength));
            return target;
        },
    },
});
