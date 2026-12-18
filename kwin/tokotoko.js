const timer = new QTimer();
timer.singleShot = true;
let lastSnapshot = "";
const shellClasses = ["tokotoko", "plasmashell", "org.kde.plasmashell"];

function bounds(rect) {
    return [rect.x, rect.y, rect.width, rect.height];
}

function report() {
    const desktop = workspace.currentDesktop;
    const visible = workspace.stackingOrder.filter(window =>
        !window.minimized && (window.onAllDesktops || window.desktops.includes(desktop))
    );
    // KWin can report layer surfaces as normal windows.
    const windows = visible.filter(window =>
        window.normalWindow && !window.specialWindow &&
        !shellClasses.includes(window.resourceClass.toLowerCase())
    );
    const snapshot = {
        desktop: desktop.id,
        outputs: workspace.screens.map(screen => ({
            name: screen.name,
            scale: screen.devicePixelRatio,
            rect: bounds(screen.geometry),
            // WorkArea covers all screens.
            work: bounds(workspace.clientArea(KWin.MaximizeArea, screen, desktop)),
            fullscreen: visible.some(window => window.fullScreen && window.output === screen)
        })),
        windows: windows.map((window, z) => window.fullScreen ? null : ({
            id: window.internalId.toString(),
            class: String(window.resourceClass),
            rect: bounds(window.frameGeometry),
            z
        })).filter(window => window !== null)
    };
    const json = JSON.stringify(snapshot);
    if (json !== lastSnapshot) {
        lastSnapshot = json;
        callDBus("org.tokotoko.Pet", "/org/tokotoko/Pet", "org.tokotoko.Pet", "Update", json);
    }
    // Reserved area changes have no KWin scripting signal.
    timer.interval = 500;
    timer.start();
}

function schedule() {
    if (!timer.active || timer.interval !== 30) {
        timer.interval = 30;
        timer.start();
    }
}

function watchWindow(window) {
    if (window.resourceClass === "tokotoko") {
        return;
    }
    window.frameGeometryChanged.connect(schedule);
    window.minimizedChanged.connect(schedule);
    window.fullScreenChanged.connect(schedule);
    window.desktopsChanged.connect(schedule);
    window.outputChanged.connect(schedule);
    window.windowClassChanged.connect(schedule);
    window.stackingOrderChanged.connect(schedule);
    schedule();
}

let screens = [];
function watchScreens() {
    const current = workspace.screens;
    for (const screen of current) {
        if (!screens.includes(screen)) {
            screen.geometryChanged.connect(schedule);
            screen.scaleChanged.connect(schedule);
        }
    }
    screens = current;
    schedule();
}

timer.timeout.connect(report);
workspace.windowAdded.connect(watchWindow);
workspace.windowRemoved.connect(schedule);
workspace.currentDesktopChanged.connect(schedule);
workspace.screensChanged.connect(watchScreens);
workspace.windowList().forEach(watchWindow);
watchScreens();
