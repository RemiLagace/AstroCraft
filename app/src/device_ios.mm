// Ce que seul iOS demande : garder l'écran allumé, et la feuille de partage pour sortir une image de l'application.
#include "device.h"

#include <QFile>

#import <UIKit/UIKit.h>

void iosKeepScreenOn(bool on)
{
    dispatch_async(dispatch_get_main_queue(), ^{ UIApplication.sharedApplication.idleTimerDisabled = on; });
}

bool iosShare(const QString &path)
{
    if (!QFile::exists(path))
        return false;
    UIWindow *window = nil;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if ([scene isKindOfClass:UIWindowScene.class])
            window = ((UIWindowScene *)scene).keyWindow ?: window;
    }
    UIViewController *above = window.rootViewController;
    while (above.presentedViewController)
        above = above.presentedViewController;
    if (!above)
        return false;
    UIActivityViewController *sheet = [[UIActivityViewController alloc] initWithActivityItems:@[ [NSURL fileURLWithPath:path.toNSString()] ]
                                                                        applicationActivities:nil];
    // Sur iPad, la feuille est une bulle : sans point d'attache, iOS ferme l'application
    sheet.popoverPresentationController.sourceView = above.view;
    sheet.popoverPresentationController.sourceRect = CGRectMake(CGRectGetMidX(above.view.bounds), CGRectGetMidY(above.view.bounds), 1, 1);
    sheet.popoverPresentationController.permittedArrowDirections = 0;
    [above presentViewController:sheet animated:YES completion:nil];
    return true;
}
