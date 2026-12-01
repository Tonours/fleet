import AppKit
import CoreServices
import UserNotifications

func finish(_ code: Int32, _ message: String? = nil) -> Never {
    if let message = message {
        FileHandle.standardError.write(Data((message + "\n").utf8))
    }
    exit(code)
}

func printJSON(_ value: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else {
        finish(2, "Fleet could not encode its notification status.")
    }
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write(Data("\n".utf8))
}

let args = Array(CommandLine.arguments.dropFirst())
let statusOnly = args == ["--status"]
let requestOnly = args == ["--request"] || args.isEmpty
let validateOnly = args.count == 5 && args.first == "--validate"
let fields = validateOnly ? Array(args.dropFirst()) : args
let content = UNMutableNotificationContent()

if !statusOnly && !requestOnly {
    guard fields.count == 4, ["request", "done"].contains(fields[3]) else {
        finish(2, "Usage: fleet-notify TITLE SUBTITLE BODY request|done; --status; --request; --validate TITLE SUBTITLE BODY request|done")
    }
    content.title = fields[0]
    content.subtitle = fields[1]
    content.body = fields[2]
    let sound = fields[3] == "request" ? "Glass.aiff" : "Hero.aiff"
    content.sound = UNNotificationSound(named: UNNotificationSoundName(rawValue: sound))
    if validateOnly {
        printJSON(["title": content.title, "subtitle": content.subtitle, "body": content.body, "sound": sound])
        finish(0)
    }
}

let registered = LSRegisterURL(Bundle.main.bundleURL as CFURL, true)
guard registered == noErr else {
    finish(3, "Fleet could not register its notification bundle (\(registered)); restart Fleet or run fleet-service setup.")
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let center = UNUserNotificationCenter.current()

// Accessed only on the main queue, including the authorization callback below.
var submitted = false

// The daemon's subprocess deadline is longer. Permission requests are explicit
// owner actions and get enough time for the system dialog to be answered.
DispatchQueue.main.asyncAfter(deadline: .now() + (requestOnly ? 120 : 8)) {
    finish(submitted ? 4 : 3, "Fleet notification service timed out; check the logged-in macOS session and System Settings > Notifications > Fleet.")
}

func submit() {
    let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
    submitted = true
    center.add(request) { error in
        if let error = error {
            // Only framework validation errors prove rejection. An XPC error
            // may lose the reply after acceptance, so it must not be replayed.
            let code: Int32 = (error as NSError).domain == UNErrorDomain ? 5 : 4
            finish(code, "Fleet notification failed: \(error.localizedDescription)")
        }
        finish(0)
    }
}

center.getNotificationSettings { settings in
    DispatchQueue.main.async {
        if statusOnly {
            printJSON([
                "bundleIdentifier": Bundle.main.bundleIdentifier ?? "",
                "authorization": settings.authorizationStatus.rawValue,
                "alertsEnabled": settings.alertSetting == .enabled,
                "soundsEnabled": settings.soundSetting == .enabled,
            ])
            finish(0)
        }
        if requestOnly {
            center.requestAuthorization(options: [.alert, .sound]) { granted, error in
                if let error = error {
                    finish(3, "Fleet notification permission failed: \(error.localizedDescription)")
                }
                if !granted {
                    finish(3, "Enable Fleet in System Settings > Notifications. Fleet keeps using its previous notification sender until then.")
                }
                finish(0)
            }
            return
        }
        guard settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional else {
            // No request has been submitted: the daemon may safely use its old sender.
            finish(3, "Enable Fleet notifications by opening Fleet.app in the Fleet data folder.")
        }
        submit()
    }
}
app.run()
