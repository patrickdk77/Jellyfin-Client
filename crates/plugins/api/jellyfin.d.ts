declare module "jellyfin" {
    export type Json = string | number | boolean | null | Json[] | { [key: string]: Json };
    export type Awaitable<T> = T | Promise<T>;

    /** A library item as the Jellyfin server sends it. */
    export interface Item {
        Id: string;
        Name: string;
        Type: string;
        SeriesId?: string;
        SeriesName?: string;
        SeasonId?: string;
        SeasonName?: string;
        ParentId?: string;
        IndexNumber?: number;
        ParentIndexNumber?: number;
        ProductionYear?: number;
        PremiereDate?: string;
        RunTimeTicks?: number;
        Overview?: string;
        CommunityRating?: number;
        CriticRating?: number;
        OfficialRating?: string;
        Genres?: string[];
        ProviderIds?: Record<string, string>;
        ImageTags?: Record<string, string>;
        BackdropImageTags?: string[];
        UserData?: {
            Played?: boolean;
            IsFavorite?: boolean;
            PlayCount?: number;
            PlaybackPositionTicks?: number;
            PlayedPercentage?: number;
        };
        [key: string]: any;
    }

    export interface MediaSource {
        Id: string;
        Name?: string;
        Container?: string;
        MediaStreams?: MediaStream[];
        [key: string]: any;
    }

    export interface MediaStream {
        Index: number;
        Type: string;
        Codec?: string;
        Language?: string;
        DisplayTitle?: string;
        IsDefault?: boolean;
        IsForced?: boolean;
        [key: string]: any;
    }

    export interface User {
        id: string;
        name: string;
        isAdmin: boolean;
    }

    export interface Server {
        id: string;
        name: string;
        version: string;
        url: string;
    }

    /** `playback.*` events need `player` or `library`. `item.view` and `library.changed` need `library`. */
    export interface Events {
        /** Sent once a user is signed in, and again after a switch of user or server. */
        ready: { user: User | null; server: Server | null };
        navigate: { route: string; itemId: string | null };
        "playback.start": { item: Item; mediaSource: MediaSource };
        /** At most once per second. */
        "playback.progress": { positionMs: number; durationMs: number; paused: boolean };
        "playback.pause": { positionMs: number };
        "playback.resume": { positionMs: number };
        "playback.seek": { positionMs: number };
        "playback.stop": { item: Item; positionMs: number; completed: boolean };
        /** Volume, speed or a track changed. */
        "playback.change": {
            volume: number;
            muted: boolean;
            rate: number;
            audioTrack: number | null;
            subtitleTrack: number | null;
        };
        "item.view": { item: Item };
        "library.changed": undefined;
        "theme.changed": { tokens: Record<string, string> };
        "settings.changed": { key: string; value: SettingValue };
        "window.focus": undefined;
        "window.blur": undefined;
    }

    export type Unsubscribe = () => void;
    export function on<K extends keyof Events>(event: K, cb: (data: Events[K]) => unknown): Unsubscribe;

    export type QueryValue = string | number | boolean | null | undefined | readonly (string | number)[];
    export interface ApiOptions {
        query?: Record<string, QueryValue> | URLSearchParams;
        body?: unknown;
    }

    /**
     * The Jellyfin server API as the current user. The app signs the requests.
     * `{userId}` in a path is replaced by the id of the current user.
     */
    export const api: {
        /** Needs `library`. */
        get<T = any>(path: string, options?: ApiOptions): Promise<T>;
        /** Needs `library:write`. */
        post<T = any>(path: string, options?: ApiOptions): Promise<T>;
        /** Needs `library:write`. */
        delete<T = any>(path: string, options?: ApiOptions): Promise<T>;
        imageUrl(itemId: string, type?: string, options?: Record<string, string | number | undefined>): string;
    };

    export interface HttpOptions {
        method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD";
        headers?: Record<string, string | number | undefined>;
        /** An object is sent as JSON, URLSearchParams as a form. */
        body?: string | object;
        /** 15000 by default, 120000 at most. */
        timeoutMs?: number;
    }

    export interface HttpResponse {
        status: number;
        ok: boolean;
        headers: Record<string, string> & { get(name: string): string | null };
        text(): Promise<string>;
        json<T = any>(): Promise<T>;
    }

    /** Needs `net:<host>` for every host, including the ones it redirects to. Responses are limited to 4 MiB. */
    export const http: {
        fetch(url: string | URL, options?: HttpOptions): Promise<HttpResponse>;
    };

    export interface PlayerState {
        playing: boolean;
        paused: boolean;
        positionMs: number;
        durationMs: number;
        volume: number;
        muted: boolean;
        rate: number;
        audioTrack: number | null;
        subtitleTrack: number | null;
        item: Item | null;
        mediaSource: MediaSource | null;
    }

    export interface PlayOptions {
        startMs?: number;
        mediaSourceId?: string;
        audioTrack?: number;
        subtitleTrack?: number;
        /** Item ids to play afterwards. */
        queue?: string[];
    }

    export interface SkipSegment {
        startMs: number;
        endMs: number;
        type?: "intro" | "outro" | "recap" | "preview" | "commercial" | "skip" | (string & {});
        label?: string;
        /** Skip without asking. */
        auto?: boolean;
    }

    export type PlayerProperty =
        | "audio-delay"
        | "deband"
        | "deband-grain"
        | "deband-iterations"
        | "deband-range"
        | "deband-threshold"
        | "speed"
        | "sub-ass-override"
        | "sub-back-color"
        | "sub-bold"
        | "sub-border-color"
        | "sub-border-size"
        | "sub-color"
        | "sub-delay"
        | "sub-font"
        | "sub-font-size"
        | "sub-margin-y"
        | "sub-outline-color"
        | "sub-outline-size"
        | "sub-pos"
        | "sub-scale"
        | "sub-shadow-offset"
        | "video-aspect"
        | "video-aspect-override"
        | "volume-gain";

    /** Commands need `player`. `state` and `queue()` need `player` or `library`. */
    export const player: {
        readonly state: PlayerState;
        play(itemId: string, options?: PlayOptions): void;
        pause(): void;
        resume(): void;
        toggle(): void;
        stop(): void;
        next(): void;
        previous(): void;
        seek(ms: number): void;
        seekBy(ms: number): void;
        /** 0 to 100. */
        setVolume(volume: number): void;
        /** 0.25 to 4. */
        setRate(rate: number): void;
        /** The `Index` of a media stream. */
        setAudioTrack(index: number): void;
        /** The `Index` of a media stream, or null to turn subtitles off. */
        setSubtitleTrack(index: number | null): void;
        setProperty(name: PlayerProperty, value: string | number | boolean): void;
        /** Replaces the segments of the current video. The app performs the skips itself. */
        setSkipSegments(segments: SkipSegment[]): void;
        queue(): Promise<Item[]>;
    };

    export type Child = Node | string | number | boolean | null | undefined | Child[];
    export type Image = { itemId: string; type: string; width?: number } | { url: string };

    export interface Props {
        id?: string;
        class?: string | (string | false | null | undefined)[];
        className?: string;
        text?: string | number;
        icon?: string;
        /** An external url needs a `net:` permission for its host. */
        image?: Image;
        attrs?: Record<string, string | number | boolean | null | undefined>;
        style?: Record<string, string | number | null | undefined>;
        children?: Child;
        onClick?: (event: any) => unknown;
        onHover?: (event: any) => unknown;
        onChange?: (event: any) => unknown;
        onKey?: (event: any) => unknown;
        /** A route to open on click, such as `item/<id>`. */
        navigate?: string;
        /** Makes the node behave like a card of this item. */
        itemId?: string;
    }

    export interface Node extends Props {
        tag?: string;
    }

    /** At most 32 levels and 2000 nodes. */
    export type Tree = Node | Child[];

    export type Component<P = any> = (props: P & { children?: Child }) => Child;
    export function h(tag: string, props?: (Props & Record<string, unknown>) | null, ...children: Child[]): Node;
    export function h<P>(tag: Component<P>, props?: P | null, ...children: Child[]): Child;
    export namespace h {
        const Fragment: Component<{}>;
        namespace JSX {
            type Element = any;
            interface ElementChildrenAttribute {
                children: {};
            }
            interface IntrinsicElements {
                [tag: string]: Props & Record<string, any>;
            }
        }
    }

    export interface Handle {
        remove(): void;
    }
    export interface TreeHandle extends Handle {
        update(node: Tree): void;
    }
    export interface RenderHandle extends Handle {
        /** Asks the app to call the callback again where the result is visible. */
        refresh(): void;
    }
    export interface ViewHandle extends RenderHandle {
        update(view: Tree | Item[]): void;
    }

    export type Position = "before" | "after" | "prepend" | "append" | "replace";

    /** The app element a decorator is asked about. */
    export interface Element {
        key: string;
        tag: string;
        id: string;
        classes: string[];
        itemId: string | null;
        itemType: string | null;
        text: string;
        attrs: Record<string, string>;
    }

    export interface DialogButton {
        id: string;
        label: string;
        primary?: boolean;
    }

    /** Needs `ui`. */
    export const ui: {
        h: typeof h;
        readonly route: string;
        insert(selector: string, position: Position, node: Tree): TreeHandle;
        /** Asked once for each distinct element. The answer is kept until `refresh()`. */
        decorate(
            selector: string,
            fn: (element: Element) => Awaitable<Tree | null | undefined>,
            options?: { position?: Position; key?: string },
        ): RenderHandle;
        listen(
            selector: string,
            handlers: { onClick?: (element: any) => unknown; onHover?: (element: any) => unknown },
        ): Handle;
        hide(selector: string): Handle;
        addClass(selector: string, name: string): Handle;
        /** Pass `items` for a normal row of cards, or `render` for anything else. */
        homeSection(section: {
            id: string;
            title: string;
            /** Row number, 0 is the top. The end by default. */
            position?: number;
            items?: Item[];
            render?: () => Awaitable<Tree | Item[] | null>;
        }): ViewHandle;
        page(page: {
            route: string;
            title: string;
            render: (request: any) => Awaitable<Tree | Item[] | null>;
        }): ViewHandle;
        navItem(item: { title: string; icon?: string; route: string }): Handle;
        menuItem(item: {
            where: "item" | "player";
            title: string;
            icon?: string;
            /** Item types that show the entry, or a function that decides for each item. */
            when?: { types: string[] } | ((item: Item) => Awaitable<boolean>);
            onClick: (item: Item) => unknown;
        }): RenderHandle;
        overlay(overlay: { effect: "snow" | "rain" | "leaves" | "petals" | (string & {}); density?: number }): Handle;
        toast(text: string, options?: { tone?: "info" | "success" | "warning" | "error" }): void;
        /** Resolves with the id of the button, or null when the dialog was closed. */
        dialog(dialog: { title: string; body?: string | Tree; buttons?: DialogButton[] }): Promise<string | null>;
        navigate(route: string): void;
    };

    export const styles: {
        /** Needs `styles`. */
        add(css: string): Handle & { update(css: string): void };
        /** The current value of a theme variable, such as `--accent`. */
        token(name: string): string | null;
    };

    export interface Filters {
        "home.sections": any[];
        "home.resume": Item[];
        "home.nextup": Item[];
        "home.latest": Item[];
        "library.views": Item[];
        "item.streams": MediaStream[];
    }

    /** Needs `library`. The app shows the unfiltered data until the answer arrives. */
    export const data: {
        filter<K extends keyof Filters>(
            name: K,
            fn: (data: Filters[K]) => Awaitable<Filters[K] | null | undefined | void>,
        ): RenderHandle;
    };

    export type SettingValue = string | number | boolean | string[];

    /** The settings that manifest.json declares. */
    export const settings: {
        get<T extends SettingValue = any>(key: string): T;
        all(): Record<string, SettingValue>;
        set(key: string, value: SettingValue): void;
        onChange(key: string, cb: (value: any) => unknown): Unsubscribe;
        onChange(cb: (change: { key: string; value: any }) => unknown): Unsubscribe;
    };

    /** JSON values, 1 MiB per plugin. */
    export const storage: {
        get<T = any>(key: string): T | undefined;
        get<T>(key: string, fallback: T): T;
        set(key: string, value: unknown): void;
        delete(key: string): void;
        keys(): string[];
    };

    /** Needs `ui`. */
    export const keys: {
        /** For example `bind("ctrl+shift+k", "Open search", search)`. */
        bind(combo: string, label: string, cb: (event: any) => unknown): Handle;
    };

    export const timers: {
        setTimeout: typeof setTimeout;
        setInterval: typeof setInterval;
        clearTimeout: typeof clearTimeout;
        clearInterval: typeof clearInterval;
        sleep(ms: number): Promise<void>;
    };

    export interface Log {
        (...values: unknown[]): void;
        debug(...values: unknown[]): void;
        info(...values: unknown[]): void;
        warn(...values: unknown[]): void;
        error(...values: unknown[]): void;
    }
    export const log: Log;

    /** A system notification. Needs `notifications`. */
    export function notify(title: string, body?: string): void;

    export interface Activity {
        type?: "playing" | "listening" | "watching" | "competing";
        name?: string;
        details?: string;
        state?: string;
        startMs?: number;
        endMs?: number;
        largeImage?: string;
        largeText?: string;
        smallImage?: string;
        smallText?: string;
        buttons?: { label: string; url: string }[];
    }

    /** Needs `discord`. */
    export const discord: {
        /** `clientId` is the id of your Discord application. Pass null to clear the activity. */
        setActivity(activity: Activity | null, clientId: string): void;
    };

    export type Bytes = string | ArrayBuffer | ArrayBufferView;
    export interface HashOptions {
        encoding?: "hex" | "base64";
    }
    export const crypto: {
        md5(value: Bytes, options?: HashOptions): string;
        sha1(value: Bytes, options?: HashOptions): string;
        sha256(value: Bytes, options?: HashOptions): string;
        hmac(algorithm: "md5" | "sha1" | "sha256", key: Bytes, value: Bytes, options?: HashOptions): string;
    };

    export interface Jellyfin {
        on: typeof on;
        api: typeof api;
        http: typeof http;
        player: typeof player;
        ui: typeof ui;
        styles: typeof styles;
        data: typeof data;
        settings: typeof settings;
        storage: typeof storage;
        keys: typeof keys;
        timers: typeof timers;
        log: Log;
        notify: typeof notify;
        discord: typeof discord;
        crypto: typeof crypto;
        h: typeof h;
        /** Null until the `ready` event. */
        readonly user: User | null;
        /** Null until the `ready` event. */
        readonly server: Server | null;
        readonly plugin: { id: string; name: string; version: string };
        readonly appVersion: string;
    }
    export const jf: Jellyfin;
    export default jf;
}

declare const jf: import("jellyfin").Jellyfin;
declare const h: typeof import("jellyfin").h;

declare namespace h {
    namespace JSX {
        type Element = any;
        interface ElementChildrenAttribute {
            children: {};
        }
        interface IntrinsicElements {
            [tag: string]: import("jellyfin").Props & Record<string, any>;
        }
    }
}

declare function setTimeout<A extends unknown[]>(fn: (...args: A) => unknown, ms?: number, ...args: A): number;
/** Repeats every 10 ms at most. */
declare function setInterval<A extends unknown[]>(fn: (...args: A) => unknown, ms?: number, ...args: A): number;
declare function clearTimeout(id: number | null | undefined): void;
declare function clearInterval(id: number | null | undefined): void;
declare function structuredClone<T>(value: T): T;
declare function btoa(text: string): string;
declare function atob(text: string): string;

declare const console: {
    log(...values: unknown[]): void;
    debug(...values: unknown[]): void;
    info(...values: unknown[]): void;
    warn(...values: unknown[]): void;
    error(...values: unknown[]): void;
};

declare const crypto: {
    randomUUID(): string;
    getRandomValues<T extends ArrayBufferView>(target: T): T;
};

declare class TextEncoder {
    readonly encoding: "utf-8";
    encode(text?: string): Uint8Array;
}

declare class TextDecoder {
    readonly encoding: "utf-8";
    decode(bytes?: ArrayBuffer | ArrayBufferView): string;
}

declare class URLSearchParams implements Iterable<[string, string]> {
    constructor(init?: string | Record<string, unknown> | Iterable<readonly [string, unknown]>);
    readonly size: number;
    get(name: string): string | null;
    getAll(name: string): string[];
    has(name: string): boolean;
    set(name: string, value: unknown): void;
    append(name: string, value: unknown): void;
    delete(name: string): void;
    sort(): void;
    forEach(fn: (value: string, name: string, params: URLSearchParams) => void): void;
    keys(): IterableIterator<string>;
    values(): IterableIterator<string>;
    entries(): IterableIterator<[string, string]>;
    [Symbol.iterator](): IterableIterator<[string, string]>;
    toString(): string;
}

declare class URL {
    constructor(href: string | URL, base?: string | URL);
    static canParse(href: string, base?: string): boolean;
    href: string;
    protocol: string;
    username: string;
    password: string;
    host: string;
    hostname: string;
    port: string;
    pathname: string;
    search: string;
    hash: string;
    readonly origin: string;
    readonly searchParams: URLSearchParams;
    toString(): string;
    toJSON(): string;
}
