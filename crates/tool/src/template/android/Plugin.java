package engine;

import android.app.Activity;
import org.json.JSONException;
import org.json.JSONObject;

/** Calls a native SDK. Place it in {@code plugins/<name>/android}. */
public interface Plugin {
    /** Called once when the screen is created. */
    void start(Activity activity);

    /** Receives requests the game sent with {@code World::call_native}. Called on the UI thread. */
    void call(JSONObject payload) throws JSONException;
}
