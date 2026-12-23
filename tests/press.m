// Loaded into the lector that tests/mac.py starts, and into no other: it gives that program key presses from the inside,
// so that nothing touches the keyboard, the mouse or the screen of whoever sits at the computer. A line each way over a socket:
//   key MODIFIERS CODE TEXT   a key pressed and let go; MODIFIERS from "csao" (cmd, shift, alt, ctrl) or "-"
//   windows                   the titles of the windows that show, the one with the keys first
//   photo FILE                a picture of the window with the keys, as the screen has it
//   quit | reopen             what the Dock asks
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <QuartzCore/QuartzCore.h>
#import <dlfcn.h>
#import <objc/runtime.h>
#import <sys/socket.h>
#import <sys/un.h>

// The program thinks that it is in front and has the keys, and the desktop knows nothing of it: its windows are clear, the
// mouse goes through them, and it never comes forward. So whoever works at the computer is not disturbed, nor writes in it.
static __weak NSWindow *key;

static void give(NSWindow *to) {
    NSWindow *from = key;
    if (from == to) return;
    key = to;
    [from resignKeyWindow];
    [to becomeKeyWindow];
}

static NSWindow *front(void) {
    if (key.visible) return key;
    for (NSWindow *w in NSApp.orderedWindows) if (w.visible && w.canBecomeKeyWindow) { give(w); return w; }
    return nil;
}

static void put(Class class, SEL name, id block) {
    Method method = class_getInstanceMethod(class, name);
    if (method) class_replaceMethod(class, name, imp_implementationWithBlock(block), method_getTypeEncoding(method));
}

static void hide(void) {
    void (*order)(id, SEL, NSInteger, NSInteger) = (void *)class_getMethodImplementation(NSWindow.class, @selector(orderWindow:relativeTo:));
    put(NSWindow.class, @selector(orderWindow:relativeTo:), ^(NSWindow *w, NSInteger how, NSInteger other) {
        w.alphaValue = 0;
        w.ignoresMouseEvents = YES;
        order(w, @selector(orderWindow:relativeTo:), how, other);
    });
    put(NSWindow.class, @selector(makeKeyAndOrderFront:), ^(NSWindow *w, id sender) { [w orderWindow:NSWindowAbove relativeTo:0]; give(w); });
    put(NSWindow.class, @selector(makeKeyWindow), ^(NSWindow *w) { give(w); });
    put(NSWindow.class, @selector(isKeyWindow), ^BOOL(NSWindow *w) { return w == key; });
    put(NSApplication.class, @selector(keyWindow), ^(id app) { return key; });
    put(NSApplication.class, @selector(isActive), ^BOOL(id app) { return YES; });
    put(NSApplication.class, @selector(activate), ^(id app) {});
    put(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(id app, BOOL all) {});
    put(NSRunningApplication.class, @selector(activateWithOptions:), ^BOOL(id app, NSUInteger how) { return YES; });
    put(NSApplication.class, @selector(setActivationPolicy:), ^BOOL(id app, NSInteger policy) { return YES; });
}

static NSString *photo(NSString *path) {
    // Gone from the newest headers, still in the system: a program may always look at its own windows.
    CGImageRef (*take)(CGRect, uint32_t, uint32_t, uint32_t) = dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
    front().alphaValue = 1;
    [CATransaction flush];
    CGImageRef image = take ? take(CGRectNull, 1 << 3, (uint32_t)front().windowNumber, 1) : nil;
    front().alphaValue = 0;
    if (!image) return @"no picture";
    NSData *png = [[[NSBitmapImageRep alloc] initWithCGImage:image] representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    return [png writeToFile:path atomically:YES] ? @"ok" : @"not written";
}

static NSString *answer(NSString *line) {
    NSArray<NSString *> *words = [line componentsSeparatedByString:@" "];
    if ([words[0] isEqual:@"windows"]) {
        NSMutableArray *titles = [NSMutableArray array];
        for (NSWindow *w in NSApp.orderedWindows) if (w.visible && w.canBecomeKeyWindow) [titles insertObject:w.title atIndex:w == front() ? 0 : titles.count];
        return [titles componentsJoinedByString:@"|"];
    }
    if ([words[0] isEqual:@"photo"]) return photo(words[1]);
    if ([words[0] isEqual:@"quit"]) { [NSApp terminate:nil]; return @"ok"; }
    if ([words[0] isEqual:@"reopen"]) { [NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO]; return @"ok"; }
    NSEventModifierFlags held = 0;
    if ([words[1] containsString:@"c"]) held |= NSEventModifierFlagCommand;
    if ([words[1] containsString:@"s"]) held |= NSEventModifierFlagShift;
    if ([words[1] containsString:@"a"]) held |= NSEventModifierFlagOption;
    if ([words[1] containsString:@"o"]) held |= NSEventModifierFlagControl;
    NSString *text = [[words subarrayWithRange:NSMakeRange(3, words.count - 3)] componentsJoinedByString:@" "].stringByRemovingPercentEncoding;
    if ((held & NSEventModifierFlagShift) && (held & NSEventModifierFlagCommand)) {
        // A menu knows these only as the keyboard makes them. Made here and given to ourselves: it is not posted to the desktop.
        CGEventRef made = CGEventCreateKeyboardEvent(NULL, words[2].intValue, true);
        CGEventSetFlags(made, (CGEventFlags)held);
        [NSApp sendEvent:[NSEvent eventWithCGEvent:made]];
        CFRelease(made);
        return @"ok";
    }
    for (NSNumber *type in @[@(NSEventTypeKeyDown), @(NSEventTypeKeyUp)]) {
        [NSApp sendEvent:[NSEvent keyEventWithType:type.unsignedIntegerValue location:NSZeroPoint modifierFlags:held timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:front().windowNumber context:nil characters:text charactersIgnoringModifiers:text isARepeat:NO keyCode:words[2].intValue]];
    }
    return @"ok";
}

__attribute__((constructor)) static void begin(void) {
    const char *path = getenv("LECTOR_PRESS");
    if (!path) return;
    struct sockaddr_un at = { .sun_family = AF_UNIX };
    strlcpy(at.sun_path, path, sizeof at.sun_path);
    // Chromium's other processes are not to have it.
    unsetenv("DYLD_INSERT_LIBRARIES");
    unsetenv("LECTOR_PRESS");
    int door = socket(AF_UNIX, SOCK_STREAM, 0);
    if (bind(door, (struct sockaddr *)&at, sizeof at) || listen(door, 1)) return;
    // Known to the system as a helper: no icon in the Dock.
    ProcessSerialNumber self = { 0, kCurrentProcess };
    TransformProcessType(&self, kProcessTransformToUIElementApplication);
    hide();
    [NSThread detachNewThreadWithBlock:^{
        FILE *talk = fdopen(accept(door, NULL, NULL), "r+");
        char line[4096];
        while (talk && fgets(line, sizeof line, talk)) {
            line[strcspn(line, "\n")] = 0;
            NSString *said = @(line);
            __block NSString *back;
            dispatch_sync(dispatch_get_main_queue(), ^{ back = answer(said); });
            fseek(talk, 0, SEEK_CUR);
            fprintf(talk, "%s\n", back.UTF8String);
            fflush(talk);
        }
    }];
}
