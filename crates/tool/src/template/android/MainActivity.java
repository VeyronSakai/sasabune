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

    /** ゲームに返事を届ける。どのスレッドから呼んでもよい。 */
    public static void reply(String plugin, JSONObject payload) {
        deliver(plugin, payload.toString());
    }

    @Override
    protected void onCreate(Bundle state) {
        plugins = Plugins.create();
        super.onCreate(state);
        plugins.values().forEach(plugin -> plugin.start(this));
    }

    /** ゲームのスレッドから呼ばれる。 */
    void call(String name, String payload) {
        runOnUiThread(() -> {
            Plugin plugin = plugins.get(name);
            if (plugin == null) {
                Log.e("engine", name + " というプラグインはありません");
                return;
            }
            try {
                plugin.call(new JSONObject(payload));
            } catch (JSONException error) {
                Log.e("engine", name + ": 要求を読めません", error);
            }
        });
    }
}
