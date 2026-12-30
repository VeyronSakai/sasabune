import UIKit

/// Shows a confirmation screen in place of an ad SDK. Real SDKs are connected the same way.
final class FakeAds: EnginePlugin {
    func call(_ payload: [String: Any]) {
        guard payload["show"] as? String == "rewarded" else {
            return Engine.reply("ads", ["error": "unknown request"])
        }
        let alert = UIAlertController(
            title: "広告の見本", message: "最後まで見ると、ごほうびがもらえます。", preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "最後まで見る", style: .default) { _ in
            Engine.reply("ads", ["rewarded": true])
        })
        alert.addAction(UIAlertAction(title: "閉じる", style: .cancel) { _ in
            Engine.reply("ads", ["rewarded": false])
        })
        guard let screen = Engine.viewController else {
            return Engine.reply("ads", ["rewarded": false])
        }
        screen.present(alert, animated: true)
    }
}
