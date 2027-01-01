import UserNotifications

/// The notification that announces the end of the timer.
enum TimerNotification {
    static let duration: TimeInterval = 60
    static let categoryIdentifier = "timer.finished"
    static let repeatActionIdentifier = "timer.repeat"
    /// Fixed, so there is never more than one pending notification.
    static let requestIdentifier = "timer"

    /// "Repetir" must stay first: Double Tap runs the first non-destructive
    /// action. It has no options, so it is handled without opening the app.
    static func category() -> UNNotificationCategory {
        let repeatAction = UNNotificationAction(
            identifier: repeatActionIdentifier,
            title: "Repetir"
        )
        return UNNotificationCategory(
            identifier: categoryIdentifier,
            actions: [repeatAction],
            intentIdentifiers: []
        )
    }

    static func request() -> UNNotificationRequest {
        let content = UNMutableNotificationContent()
        content.title = "Tiempo cumplido"
        content.sound = .default
        content.categoryIdentifier = categoryIdentifier
        return UNNotificationRequest(
            identifier: requestIdentifier,
            content: content,
            trigger: UNTimeIntervalNotificationTrigger(timeInterval: duration, repeats: false)
        )
    }
}
