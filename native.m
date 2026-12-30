// The macOS pieces `ui` does not cover. Everything slow answers with an event: `onyx_next` returns them in
// order, and a byte on the pipe of `onyx_start` wakes the app. Blood calls this file on the main thread only.
#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <ServiceManagement/ServiceManagement.h>
#import <UserNotifications/UserNotifications.h>
#include <fcntl.h>
#include <unistd.h>

static NSString *const APP = @"com.nicolaspadari.onyx";
static NSString *const ACCOUNT = @"github-token";

enum { EVENT_MENU = 1, EVENT_ANSWER = 2 };
enum { ACTION_TOGGLE = 0, ACTION_REFRESH = 1, ACTION_SETTINGS = 2, ACTION_QUIT = 3 };

@interface OnyxEvent : NSObject
@property uint32_t kind;
@property uint64_t ident;
@property int64_t status;
@property NSData *body;
@property NSHTTPURLResponse *response;
@end
@implementation OnyxEvent
@end

static NSMutableArray<OnyxEvent *> *g_events;
static OnyxEvent *g_current;
static NSData *g_text;
static uint64_t g_last_ident;
static int g_pipe[2];
static NSStatusItem *g_item;
static NSMenu *g_menu;
static NSURLSession *g_session;
static NSString *g_hint;

static NSString *string(const uint8_t *bytes, size_t len) {
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding] ?: @"";
}

/// Texts for Blood are read in two steps: their size, then `onyx_copy`.
static uint64_t give(NSData *data) {
    g_text = data ?: [NSData data];
    return g_text.length;
}

static uint64_t give_string(NSString *text) { return give([text dataUsingEncoding:NSUTF8StringEncoding]); }

void onyx_copy(uint8_t *out, size_t len) { [g_text getBytes:out length:MIN(len, g_text.length)]; }

static void post(OnyxEvent *event) {
    @synchronized(g_events) { [g_events addObject:event]; }
    (void)!write(g_pipe[1], "!", 1);
}

static void answer(uint64_t ident, int64_t status, NSData *body, NSHTTPURLResponse *response) {
    OnyxEvent *event = [OnyxEvent new];
    event.kind = EVENT_ANSWER;
    event.ident = ident;
    event.status = status;
    event.body = body;
    event.response = response;
    post(event);
}

@interface OnyxTarget : NSObject <UNUserNotificationCenterDelegate>
@end
@implementation OnyxTarget
- (void)send:(int64_t)action {
    OnyxEvent *event = [OnyxEvent new];
    event.kind = EVENT_MENU;
    event.status = action;
    post(event);
}
- (void)choose:(NSMenuItem *)item { [self send:item.tag]; }
- (void)press:(id)sender {
    if (NSApp.currentEvent.type == NSEventTypeRightMouseUp) {
        // The menu belongs to the item only while it is open, so a left click keeps its action.
        g_item.menu = g_menu;
        [g_item.button performClick:nil];
        g_item.menu = nil;
    } else {
        [self send:ACTION_TOGGLE];
    }
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))done {
    done(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
    didReceiveNotificationResponse:(UNNotificationResponse *)response
             withCompletionHandler:(void (^)(void))done {
    NSURL *url = [NSURL URLWithString:response.notification.request.content.userInfo[@"url"] ?: @""];
    if (url && [response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier]) {
        dispatch_async(dispatch_get_main_queue(), ^{ [NSWorkspace.sharedWorkspace openURL:url]; });
    }
    done();
}
@end

static OnyxTarget *g_target;

/// Lucide `circle-dot`, `circle-dot-dashed` and `circle-x`, with thicker strokes that suit this size.
/// Template images, so macOS draws them like the rest of the menu bar.
static NSImage *glyph(uint32_t state) {
    static NSString *const paths[] = {
        @"<circle cx='12' cy='12' r='10'/><circle cx='12' cy='12' r='1'/>",
        @"<path d='M10.1 2.18a9.93 9.93 0 0 1 3.8 0'/><path d='M17.6 3.71a9.95 9.95 0 0 1 2.69 2.7'/>"
        @"<path d='M21.82 10.1a9.93 9.93 0 0 1 0 3.8'/><path d='M20.29 17.6a9.95 9.95 0 0 1-2.7 2.69'/>"
        @"<path d='M13.9 21.82a9.94 9.94 0 0 1-3.8 0'/><path d='M6.4 20.29a9.95 9.95 0 0 1-2.69-2.7'/>"
        @"<path d='M2.18 13.9a9.93 9.93 0 0 1 0-3.8'/><path d='M3.71 6.4a9.95 9.95 0 0 1 2.7-2.69'/>"
        @"<circle cx='12' cy='12' r='1'/>",
        @"<circle cx='12' cy='12' r='10'/><path d='m15 9-6 6'/><path d='m9 9 6 6'/>",
    };
    NSString *svg = [NSString stringWithFormat:
        @"<svg xmlns='http://www.w3.org/2000/svg' width='22' height='22' viewBox='-4.94 -4.94 33.88 33.88' "
        @"fill='none' stroke='black' stroke-width='2.6' stroke-linecap='round' stroke-linejoin='round'>%@</svg>",
        paths[MIN(state, 2u)]];
    NSImage *image = [[NSImage alloc] initWithData:[svg dataUsingEncoding:NSUTF8StringEncoding]];
    image.template = YES;
    return image;
}

/// Adds the menu bar icon and returns the descriptor that becomes readable when there are events.
int32_t onyx_start(void) {
    @autoreleasepool {
        g_events = [NSMutableArray array];
        if (pipe(g_pipe) != 0) return -1;
        for (int i = 0; i < 2; i++) {
            fcntl(g_pipe[i], F_SETFL, O_NONBLOCK);
            fcntl(g_pipe[i], F_SETFD, FD_CLOEXEC);
        }
        NSURLSessionConfiguration *config = NSURLSessionConfiguration.ephemeralSessionConfiguration;
        config.URLCache = nil;
        config.timeoutIntervalForRequest = 20;
        config.timeoutIntervalForResource = 20;
        g_session = [NSURLSession sessionWithConfiguration:config];

        [NSApplication sharedApplication];
        g_target = [OnyxTarget new];
        g_menu = [NSMenu new];
        NSArray *titles = @[@"Open Onyx", @"Refresh Now", @"Settings…", @"Quit Onyx"];
        for (NSUInteger i = 0; i < titles.count; i++) {
            if (i == ACTION_QUIT) [g_menu addItem:NSMenuItem.separatorItem];
            NSMenuItem *item = [g_menu addItemWithTitle:titles[i] action:@selector(choose:) keyEquivalent:@""];
            item.target = g_target;
            item.tag = (NSInteger)i;
        }
        g_item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
        g_item.button.image = glyph(0);
        g_item.button.imagePosition = NSImageLeading;
        g_item.button.toolTip = @"Onyx";
        g_item.button.target = g_target;
        g_item.button.action = @selector(press:);
        [g_item.button sendActionOn:NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp];
        // The notification center exists only for an app bundle.
        if (NSBundle.mainBundle.bundleIdentifier) {
            UNUserNotificationCenter.currentNotificationCenter.delegate = g_target;
        }
        return g_pipe[0];
    }
}

/// The kind of the next event, 0 without one. It stays readable until the next call.
uint32_t onyx_next(void) {
    char drained[64];
    while (read(g_pipe[0], drained, sizeof drained) > 0) {}
    @synchronized(g_events) {
        g_current = g_events.firstObject;
        if (g_current) [g_events removeObjectAtIndex:0];
    }
    return g_current.kind;
}

uint64_t onyx_event_ident(void) { return g_current.ident; }
int64_t onyx_event_status(void) { return g_current.status; }
uint64_t onyx_event_body(void) { return give(g_current.body); }
uint64_t onyx_event_header(const uint8_t *name, size_t len) {
    return give_string([g_current.response valueForHTTPHeaderField:string(name, len)] ?: @"");
}

void onyx_tray(uint32_t state, uint64_t active) {
    @autoreleasepool {
        g_item.button.image = glyph(state);
        g_item.button.title = active > 0 ? [NSString stringWithFormat:@"%llu", active] : @"";
    }
}

typedef struct { double x, y, w, h; } OnyxFrame;

/// Below the menu bar of the screen with the pointer, centered on it. `frame` comes with the wanted size.
void onyx_place(OnyxFrame *frame) {
    @autoreleasepool {
        NSPoint mouse = NSEvent.mouseLocation;
        NSScreen *screen = NSScreen.mainScreen;
        for (NSScreen *each in NSScreen.screens) if (NSMouseInRect(mouse, each.frame, NO)) screen = each;
        NSRect full = screen.frame, visible = screen.visibleFrame;
        frame->h = MIN(frame->h, visible.size.height - 16);
        double x = MIN(mouse.x - frame->w / 2, NSMaxX(full) - frame->w - 8);
        frame->x = MAX(x, NSMinX(full) + 8);
        frame->y = NSMaxY(visible) - 6 - frame->h;
    }
}

bool onyx_dark(void) {
    @autoreleasepool {
        NSArray *names = @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua];
        return [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:names]
            isEqualToString:NSAppearanceNameDarkAqua];
    }
}

/// Answers with the HTTP status, or 0 and the reason. A request with a `body` is a POST.
uint64_t onyx_fetch(const uint8_t *url, size_t url_len, const uint8_t *token, size_t token_len,
                    const uint8_t *etag, size_t etag_len, const uint8_t *body, size_t body_len) {
    @autoreleasepool {
        uint64_t ident = ++g_last_ident;
        NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:string(url, url_len)]];
        [request setValue:[@"Bearer " stringByAppendingString:string(token, token_len)]
            forHTTPHeaderField:@"Authorization"];
        [request setValue:@"application/vnd.github+json" forHTTPHeaderField:@"Accept"];
        [request setValue:@"onyx" forHTTPHeaderField:@"User-Agent"];
        if (etag_len > 0) [request setValue:string(etag, etag_len) forHTTPHeaderField:@"If-None-Match"];
        if (body_len > 0) {
            request.HTTPMethod = @"POST";
            request.HTTPBody = [NSData dataWithBytes:body length:body_len];
            [request setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
        }
        [[g_session dataTaskWithRequest:request
                      completionHandler:^(NSData *data, NSURLResponse *response, NSError *error) {
            NSHTTPURLResponse *http = (NSHTTPURLResponse *)response;
            if (error) {
                answer(ident, 0, [error.localizedDescription dataUsingEncoding:NSUTF8StringEncoding], nil);
            } else {
                answer(ident, http.statusCode, data, http);
            }
        }] resume];
        return ident;
    }
}

/// Runs a program, one argument per line. Answers with its exit status and output, or -1 if it cannot start.
uint64_t onyx_run(const uint8_t *line, size_t len) {
    @autoreleasepool {
        uint64_t ident = ++g_last_ident;
        NSArray<NSString *> *words = [string(line, len) componentsSeparatedByString:@"\n"];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            NSTask *task = [NSTask new];
            NSPipe *output = [NSPipe pipe];
            task.executableURL = [NSURL fileURLWithPath:words[0]];
            task.arguments = [words subarrayWithRange:NSMakeRange(1, words.count - 1)];
            task.standardInput = NSFileHandle.fileHandleWithNullDevice;
            task.standardError = NSFileHandle.fileHandleWithNullDevice;
            task.standardOutput = output;
            if (![task launchAndReturnError:nil]) {
                answer(ident, -1, nil, nil);
                return;
            }
            NSData *data = [output.fileHandleForReading readDataToEndOfFile];
            [task waitUntilExit];
            answer(ident, task.terminationStatus, data, nil);
        });
        return ident;
    }
}

void onyx_notify(const uint8_t *title, size_t title_len, const uint8_t *body, size_t body_len,
                 const uint8_t *url, size_t url_len) {
    if (!NSBundle.mainBundle.bundleIdentifier) return;
    @autoreleasepool {
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = string(title, title_len);
        content.body = string(body, body_len);
        content.userInfo = @{@"url": string(url, url_len)};
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:content.userInfo[@"url"]
                                                                              content:content trigger:nil];
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
                              completionHandler:^(BOOL granted, NSError *error) {
            if (granted) [center addNotificationRequest:request withCompletionHandler:nil];
        }];
    }
}

void onyx_open(const uint8_t *url, size_t len) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:string(url, len)];
        if (target) [NSWorkspace.sharedWorkspace openURL:target];
    }
}

void onyx_reveal(const uint8_t *path, size_t len) {
    @autoreleasepool {
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:string(path, len)]]];
    }
}

static NSDictionary *keychain_item(void) {
    return @{(id)kSecClass: (id)kSecClassGenericPassword, (id)kSecAttrService: APP, (id)kSecAttrAccount: ACCOUNT};
}

/// The size of the error, 0 when the token is saved.
uint64_t onyx_save_token(const uint8_t *token, size_t len) {
    @autoreleasepool {
        NSDictionary *value = @{(id)kSecValueData: [NSData dataWithBytes:token length:len]};
        OSStatus status = SecItemUpdate((CFDictionaryRef)keychain_item(), (CFDictionaryRef)value);
        if (status == errSecItemNotFound) {
            NSMutableDictionary *item = [keychain_item() mutableCopy];
            [item addEntriesFromDictionary:value];
            status = SecItemAdd((CFDictionaryRef)item, NULL);
        }
        if (status == errSecSuccess) return 0;
        return give_string(CFBridgingRelease(SecCopyErrorMessageString(status, NULL)) ?: @"Keychain error");
    }
}

/// The size of the saved token, 0 without one.
uint64_t onyx_load_token(void) {
    @autoreleasepool {
        NSMutableDictionary *query = [keychain_item() mutableCopy];
        query[(id)kSecReturnData] = @YES;
        CFTypeRef found = NULL;
        if (SecItemCopyMatching((CFDictionaryRef)query, &found) != errSecSuccess) return 0;
        return give(CFBridgingRelease(found));
    }
}

bool onyx_login_enabled(void) { return SMAppService.mainAppService.status == SMAppServiceStatusEnabled; }

/// The size of the error, 0 when macOS accepted the change.
uint64_t onyx_set_login(bool enabled) {
    @autoreleasepool {
        NSError *error = nil;
        SMAppService *service = SMAppService.mainAppService;
        BOOL done = enabled ? [service registerAndReturnError:&error] : [service unregisterAndReturnError:&error];
        return done ? 0 : give_string(error.localizedDescription);
    }
}

/// Text of the tooltip for what is under the pointer.
void onyx_hint(const uint8_t *text, size_t len) { g_hint = len > 0 ? string(text, len) : nil; }

void onyx_show_hint(void) {
    @autoreleasepool {
        NSView *view = NSApp.keyWindow.contentView;
        if (view && view.toolTip != g_hint && ![view.toolTip isEqualToString:g_hint]) view.toolTip = g_hint;
    }
}
