import Testing
import UserNotifications

@testable import EniTimerWatch

struct TimerNotificationTests {
    @Test func firesOnceAfterTheDuration() throws {
        let request = TimerNotification.request()
        let trigger = try #require(request.trigger as? UNTimeIntervalNotificationTrigger)

        #expect(trigger.timeInterval == 60)
        #expect(!trigger.repeats)
    }

    @Test func usesTheCategoryWithTheRepeatAction() {
        let request = TimerNotification.request()

        #expect(request.content.categoryIdentifier == TimerNotification.category().identifier)
    }

    @Test func repeatIsTheFirstActionAndRunsInTheBackground() throws {
        let action = try #require(TimerNotification.category().actions.first)

        #expect(action.identifier == TimerNotification.repeatActionIdentifier)
        #expect(action.title == "Repetir")
        #expect(action.options.isEmpty)
    }
}
