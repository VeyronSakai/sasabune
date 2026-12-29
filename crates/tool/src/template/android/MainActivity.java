package engine;

import android.app.NativeActivity;
import android.os.Bundle;
import android.util.Log;
import java.util.Map;
import org.json.JSONException;
import org.json.JSONObject;

public final class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("game");
    }

    private Map<String, Plugin> plugins;

    private static native void deliver(String plugin, String payload);

    /** Delivers a reply to the game. May be called from any thread. */
    public static void reply(String plugin, JSONObject payload) {
        deliver(plugin, payload.toString());
    }

    @Override
    protected void onCreate(Bundle state) {
        plugins = Plugins.create();
        super.onCreate(state);
        plugins.values().forEach(plugin -> plugin.start(this));
    }

    /** Called from the game's thread. */
    void call(String name, String payload) {
        runOnUiThread(() -> {
            Plugin plugin = plugins.get(name);
            if (plugin == null) {
                Log.e("engine", "There is no plugin " + name);
                return;
            }
            try {
                plugin.call(new JSONObject(payload));
            } catch (JSONException error) {
                Log.e("engine", name + ": cannot read the request", error);
            }
        });
    }
}
