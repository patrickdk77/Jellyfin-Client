package io.github.thororen1234.jellyfin;

import android.view.View;
import dev.gpui.mobile.GpuiInputActivity;

public class MainActivity extends GpuiInputActivity {
    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    /** Android would end the activity, and the app cannot start a second one in the same process. */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }
}
