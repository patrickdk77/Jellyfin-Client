package io.github.thororen1234.jellyfin;

import android.content.SharedPreferences;
import android.view.KeyEvent;
import java.util.ArrayList;
import java.util.List;

enum Action {
    SELECT("Select", "", KeyEvent.KEYCODE_BUTTON_A),
    BACK("Back", "", KeyEvent.KEYCODE_BUTTON_B),
    PLAY_PAUSE("Play or pause", key("MediaPlayPause", 10252), KeyEvent.KEYCODE_BUTTON_X, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK),
    PLAY("Play", key("MediaPlay", 415), KeyEvent.KEYCODE_MEDIA_PLAY),
    PAUSE("Pause", key("Pause", 19), KeyEvent.KEYCODE_MEDIA_PAUSE),
    STOP("Stop", key("MediaStop", 413), KeyEvent.KEYCODE_MEDIA_STOP),
    REWIND("Rewind", key("MediaRewind", 412), KeyEvent.KEYCODE_BUTTON_L1, KeyEvent.KEYCODE_MEDIA_REWIND),
    FAST_FORWARD("Fast forward", key("MediaFastForward", 417), KeyEvent.KEYCODE_BUTTON_R1, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD),
    PREVIOUS("Previous", key("MediaTrackPrevious", 10232), KeyEvent.KEYCODE_BUTTON_L2, KeyEvent.KEYCODE_MEDIA_PREVIOUS),
    NEXT("Next", key("MediaTrackNext", 10233), KeyEvent.KEYCODE_BUTTON_R2, KeyEvent.KEYCODE_MEDIA_NEXT),
    SUBTITLES("Subtitles", click("btnSubtitles"), KeyEvent.KEYCODE_BUTTON_THUMBL, KeyEvent.KEYCODE_CAPTIONS),
    AUDIO("Audio track", click("btnAudio"), KeyEvent.KEYCODE_BUTTON_THUMBR, KeyEvent.KEYCODE_MEDIA_AUDIO_TRACK),
    HOME("Home", key("BrowserHome", 0), KeyEvent.KEYCODE_BUTTON_SELECT),
    SEARCH("Search", key("Find", 0), KeyEvent.KEYCODE_BUTTON_Y, KeyEvent.KEYCODE_SEARCH),
    MENU("Menu", "", KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_MENU);

    final String label;
    final String script;
    private final int[] defaults;

    Action(String label, String script, int... defaults) {
        this.label = label;
        this.script = script;
        this.defaults = defaults;
    }

    static String key(String code, int keyCode) {
        return "(document.activeElement||document.body).dispatchEvent(new KeyboardEvent('keydown',{code:'" + code
                + "',keyCode:" + keyCode + ",bubbles:true,cancelable:true}))";
    }

    private static String click(String button) {
        return "document.querySelector('#videoOsdPage:not(.hide) ." + button + ":not(.hide)')?.click()";
    }

    static Action of(SharedPreferences prefs, int keyCode) {
        String saved = prefs.getString("key/" + keyCode, null);
        for (Action action : values()) {
            if (saved != null) {
                if (saved.equals(action.name())) return action;
                continue;
            }
            for (int key : action.defaults) if (key == keyCode) return action;
        }
        return null;
    }

    String keys(SharedPreferences prefs) {
        List<String> names = new ArrayList<>();
        for (int code = 1; code <= KeyEvent.getMaxKeyCode(); code++) {
            if (of(prefs, code) == this) {
                names.add(KeyEvent.keyCodeToString(code).replaceFirst("^KEYCODE_", "").replace('_', ' ').toLowerCase());
            }
        }
        return names.isEmpty() ? "None" : String.join(", ", names);
    }
}
