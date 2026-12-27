// Ce que seul iOS demande : garder l'écran allumé, la feuille de partage pour sortir une image de l'application, et ce que
// la sauvegarde laisse de côté.
#include "device.h"

#include <QFile>
#include <QMap>

#import <UIKit/UIKit.h>

void iosKeepScreenOn(bool on)
{
    dispatch_async(dispatch_get_main_queue(), ^{ UIApplication.sharedApplication.idleTimerDisabled = on; });
}

void iosMarkBackup(const QMap<QString, bool> &folders)
{
    for (auto it = folders.cbegin(); it != folders.cend(); ++it) {
        NSError *error = nil;
        NSURL *url = [NSURL fileURLWithPath:it.key().toNSString() isDirectory:YES];
        // Posée sur un dossier, la marque vaut pour tout son contenu, présent et à venir
        if (![url setResourceValue:@(it.value()) forKey:NSURLIsExcludedFromBackupKey error:&error])
            qWarning("sauvegarde : %s", error.localizedDescription.UTF8String);
    }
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
