import UserNotifications
import WatchKit

final class AppDelegate: NSObject, WKApplicationDelegate, UNUserNotificationCenterDelegate {
    let controller = TimerController(scheduler: UNUserNotificationCenter.current())

    /// Also runs when the system launches the app in the background to handle
    /// an action, so the category and the delegate must be set here.
    func applicationDidFinishLaunching() {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories([TimerNotification.category()])
    }

    /// Returns only once the next notification is scheduled, so the system does
    /// not suspend the app before that.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let actionIdentifier = response.actionIdentifier
        await controller.handle(actionIdentifier: actionIdentifier)
    }
}
