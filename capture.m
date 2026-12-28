#import <Cocoa/Cocoa.h>
#import <dlfcn.h>
static void later(double seconds, dispatch_block_t f) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds*NSEC_PER_SEC)),dispatch_get_main_queue(),f);
}
__attribute__((constructor)) static void setup(void) {
    later(1, ^{
        @autoreleasepool {
            NSWindow *w = NSApp.mainWindow ?: NSApp.windows.firstObject;
            for (NSWindow *v in NSApp.windows) if (v.visible && v.frame.size.width > 300 && v.frame.size.height > 450) w=v;
            if (!w) { NSLog(@"no window"); return; }
            NSApp.appearance = [NSAppearance appearanceNamed:strcmp(getenv("THEME"),"dark")==0 ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
            CGWarpMouseCursorPosition(CGPointMake(10,10));
            [NSApp activateIgnoringOtherApps:YES];
            [w center];
            [w makeKeyAndOrderFront:nil];
            later(3, ^{
                NSString *base = [NSString stringWithUTF8String:getenv("SHOT")];
                NSLog(@"window %@ %@ %ld scale %g",w.title,NSStringFromRect(w.frame),(long)w.windowNumber,w.backingScaleFactor);
                typedef CGImageRef (*Grab)(CGRect,CGWindowListOption,CGWindowID,CGWindowImageOption);
                Grab grab=(Grab)dlsym(RTLD_DEFAULT,"CGWindowListCreateImage");
                if(grab) {
                    CGImageRef img=grab(CGRectNull,kCGWindowListOptionIncludingWindow,(CGWindowID)w.windowNumber,kCGWindowImageBestResolution);
                    if(img) {
                        NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithCGImage:img];
                        [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:[base stringByAppendingString:@".png"] atomically:YES];
                        CGImageRelease(img);
                    }
                }
                [[@(w.windowNumber) stringValue] writeToFile:[base stringByAppendingString:@".id"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
            });
        }
    });
}
