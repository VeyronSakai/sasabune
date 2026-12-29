package engine;

import android.app.Activity;
import org.json.JSONException;
import org.json.JSONObject;

/** ネイティブの SDK を呼ぶもの。{@code plugins/<名前>/android} に置く。 */
public interface Plugin {
    /** 画面ができたときに 1 回呼ばれる。 */
    void start(Activity activity);

    /** ゲームが {@code World::call_native} で送った要求を受け取る。UI スレッドで呼ばれる。 */
    void call(JSONObject payload) throws JSONException;
}
