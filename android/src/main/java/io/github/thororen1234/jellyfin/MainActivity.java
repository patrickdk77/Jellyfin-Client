package io.github.thororen1234.jellyfin;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.SharedPreferences;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import org.json.JSONObject;

public class MainActivity extends Activity {
    private FrameLayout root;
    private SharedPreferences prefs;
    private WebView web;
    private View fullscreen;
    private WebChromeClient.CustomViewCallback exit;
    private Uri server;

    private int dp(int size) {
        return Math.round(size * getResources().getDisplayMetrics().density);
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        prefs = getSharedPreferences("client", MODE_PRIVATE);
        root = new FrameLayout(this);
        root.setBackgroundColor(0xff101010);
        root.setFitsSystemWindows(true);
        setContentView(root);
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0, this::onBackPressed);
        }
        String address = prefs.getString("server", "");
        if (address.isEmpty()) connect("");
        else open(Uri.parse(address));
    }

    private void connect(String error) {
        if (web != null) {
            ((ViewGroup) web.getParent()).removeView(web);
            web.destroy();
            web = null;
        }
        root.removeAllViews();
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setGravity(Gravity.CENTER_HORIZONTAL);
        ImageView logo = new ImageView(this);
        logo.setImageResource(R.drawable.logo);
        form.addView(logo, dp(64), dp(64));
        TextView title = new TextView(this);
        title.setText("Jellyfin");
        title.setTextSize(28);
        title.setPadding(0, dp(8), 0, dp(24));
        form.addView(title);
        EditText address = new EditText(this);
        address.setSingleLine();
        address.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        address.setHint("Server URL");
        address.setText(prefs.getString("server", ""));
        form.addView(address, -1, -2);
        if (!error.isEmpty()) {
            TextView message = new TextView(this);
            message.setText(error);
            message.setPadding(0, dp(8), 0, dp(8));
            form.addView(message);
        }
        Button next = new Button(this);
        next.setText("Connect");
        next.setAllCaps(false);
        next.setBackgroundColor(0xff007faa);
        next.setOnClickListener(v -> {
            String text = address.getText().toString().trim();
            Uri uri = Uri.parse(text.contains("://") ? text : "https://" + text).normalizeScheme();
            if (uri.getHost() == null || uri.getHost().isEmpty() || uri.getUserInfo() != null
                    || !("https".equals(uri.getScheme()) || "http".equals(uri.getScheme()))
                    || text.contains("\\") || text.contains(" ")) {
                address.setError("Enter an HTTP or HTTPS server URL");
                return;
            }
            String path = uri.getEncodedPath().replaceFirst("/web(/index\\.html)?/?$", "").replaceFirst("/+$", "");
            Uri base = uri.buildUpon().encodedPath(path).clearQuery().fragment(null).build();
            prefs.edit().putString("server", base.toString()).apply();
            open(base);
        });
        form.addView(next, -1, dp(48));
        root.addView(form, new FrameLayout.LayoutParams(Math.min(dp(380), getResources().getDisplayMetrics().widthPixels - dp(48)), -2, Gravity.CENTER));
    }

    private boolean allowed(Uri uri) {
        return uri != null && server.getScheme().equals(uri.getScheme())
                && server.getEncodedAuthority().equalsIgnoreCase(uri.getEncodedAuthority());
    }

    private void open(Uri base) {
        server = base;
        root.removeAllViews();
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        root.addView(page);
        TextView menu = new TextView(this);
        menu.setText(server.getHost() + "    ⋮");
        menu.setTextColor(Color.WHITE);
        menu.setGravity(Gravity.CENTER_VERTICAL | Gravity.END);
        menu.setPadding(dp(12), 0, dp(16), 0);
        menu.setOnClickListener(v -> new AlertDialog.Builder(this)
                .setItems(new String[]{"QuickCSS", "Local JavaScript", "Reload", "Change server"}, (dialog, which) -> {
                    if (which == 0) edit("QuickCSS");
                    if (which == 1) edit("Local JavaScript");
                    if (which == 2) web.reload();
                    if (which == 3) connect("");
                }).show());
        page.addView(menu, -1, dp(40));
        web = new WebView(this);
        page.addView(web, new LinearLayout.LayoutParams(-1, 0, 1));
        web.setBackgroundColor(0xff101010);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMediaPlaybackRequiresUserGesture(false);
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return request.isForMainFrame() && !allowed(request.getUrl());
            }
            @Override public void onPageFinished(WebView view, String url) {
                if (view != web || !allowed(Uri.parse(url))) return;
                String css = prefs.getString(server + "/QuickCSS", "");
                String js = prefs.getString(server + "/Local JavaScript", "");
                String origin = JSONObject.quote(server.getScheme() + "://" + server.getEncodedAuthority());
                view.evaluateJavascript("(()=>{if(location.origin!==new URL(" + origin + ").origin || document.getElementById('jfc-local'))return;"
                        + "const s=document.createElement('style');s.id='jfc-local';s.textContent=" + JSONObject.quote(css)
                        + ";document.head.appendChild(s);\n" + js + "\n})()", null);
            }
            @Override public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                if (view == web && request.isForMainFrame()) {
                    view.post(() -> { if (view == web) connect(error.getDescription().toString()); });
                }
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override public void onShowCustomView(View view, CustomViewCallback callback) {
                if (fullscreen != null) {
                    callback.onCustomViewHidden();
                    return;
                }
                fullscreen = view;
                exit = callback;
                root.addView(view, -1, -1);
                page.setVisibility(View.GONE);
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                view.setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION);
            }
            @Override public void onHideCustomView() {
                closeVideo();
            }
        });
        web.loadUrl(server + "/web/index.html");
    }

    private void edit(String name) {
        String key = server + "/" + name;
        EditText input = new EditText(this);
        input.setGravity(Gravity.TOP);
        input.setMinLines(6);
        input.setText(prefs.getString(key, ""));
        AlertDialog.Builder editor = new AlertDialog.Builder(this).setTitle(name);
        if (name.equals("Local JavaScript")) editor.setMessage("Scripts can access your Jellyfin account. Only run code you trust.");
        editor.setView(input).setNegativeButton("Cancel", null).setPositiveButton("Apply", (dialog, which) -> {
            prefs.edit().putString(key, input.getText().toString()).apply();
            web.reload();
        }).show();
    }

    private void closeVideo() {
        if (fullscreen == null) return;
        root.removeView(fullscreen);
        fullscreen = null;
        root.getChildAt(0).setVisibility(View.VISIBLE);
        root.setSystemUiVisibility(View.SYSTEM_UI_FLAG_VISIBLE);
        getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        exit.onCustomViewHidden();
        exit = null;
    }

    @Override public void onBackPressed() {
        if (fullscreen != null) closeVideo();
        else if (web != null && web.canGoBack()) web.goBack();
        else finish();
    }

    @Override protected void onDestroy() {
        closeVideo();
        if (web != null) {
            ((ViewGroup) web.getParent()).removeView(web);
            web.destroy();
        }
        root.removeAllViews();
        super.onDestroy();
    }
}
