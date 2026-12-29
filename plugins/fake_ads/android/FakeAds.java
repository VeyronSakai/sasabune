package fakeads;

import android.app.Activity;
import android.app.AlertDialog;
import engine.MainActivity;
import engine.Plugin;
import org.json.JSONException;
import org.json.JSONObject;

/** Shows a confirmation screen in place of an ad SDK. Real SDKs are connected the same way. */
public final class FakeAds implements Plugin {
    private Activity activity;

    @Override
    public void start(Activity activity) {
        this.activity = activity;
    }

    @Override
    public void call(JSONObject payload) throws JSONException {
        if (!payload.optString("show").equals("rewarded")) {
            MainActivity.reply("ads", new JSONObject().put("error", "unknown request"));
            return;
        }
        new AlertDialog.Builder(activity)
                .setTitle("広告の見本")
                .setMessage("最後まで見ると、ごほうびがもらえます。")
                .setPositiveButton("最後まで見る", (dialog, which) -> finish(true))
                .setNegativeButton("閉じる", (dialog, which) -> finish(false))
                .setOnCancelListener(dialog -> finish(false))
                .show();
    }

    private static void finish(boolean rewarded) {
        try {
            MainActivity.reply("ads", new JSONObject().put("rewarded", rewarded));
        } catch (JSONException error) {
            throw new IllegalStateException(error);
        }
    }
}
