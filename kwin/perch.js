const timer = new QTimer();
timer.singleShot = true;
timer.interval = 30;

function bounds(rect) {
    return [rect.x, rect.y, rect.width, rect.height];
}

function report() {
    const desktop = workspace.currentDesktop;
    // KWin reports the Perch layer surface as a normal window.
    const windows = workspace.stackingOrder.filter(window =>
        window.normalWindow && window.resourceClass !== "perch" && !window.minimized &&
        (window.onAllDesktops || window.desktops.includes(desktop))
    );
    const snapshot = {
        desktop: desktop.id,
        outputs: workspace.screens.map(screen => ({
            name: screen.name,
            scale: screen.devicePixelRatio,
            rect: bounds(screen.geometry),
            // WorkArea covers all screens.
            work: bounds(workspace.clientArea(KWin.MaximizeArea, screen, desktop)),
            fullscreen: windows.some(window => window.fullScreen && window.output === screen)
        })),
        windows: windows.map((window, z) => window.fullScreen ? null : ({
            id: window.internalId.toString(),
            class: String(window.resourceClass),
            rect: bounds(window.frameGeometry),
            z
        })).filter(window => window !== null)
    };
    callDBus("org.perch.Pet", "/org/perch/Pet", "org.perch.Pet", "Update", JSON.stringify(snapshot));
}

function schedule() {
    if (!timer.active) {
        timer.start();
    }
}

function watchWindow(window) {
    if (window.resourceClass === "perch") {
        return;
    }
    window.frameGeometryChanged.connect(schedule);
    window.minimizedChanged.connect(schedule);
    window.fullScreenChanged.connect(schedule);
    window.desktopsChanged.connect(schedule);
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
