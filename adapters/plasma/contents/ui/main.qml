import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
import "panel.js" as Panel
import "quota.js" as Quota

PlasmoidItem {
    id: root
    readonly property string orkCommand: "ork"
    property var model: null
    property string activeSource: ""
    property string queuedMode: ""
    property double lastDueSec: 0
    property double updatedAtMs: 0
    property bool iconOnly: true
    property string openAccount: ""
    property string failure: ""

    readonly property bool refreshing: activeSource.length > 0
    readonly property var accounts: model ? model.accounts : []
    readonly property bool vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    readonly property string summary: Panel.panelSummary(accounts, vertical)

    preferredRepresentation: compactRepresentation
    toolTipMainText: "Ork Quota"
    toolTipSubText: failure || Panel.hoverDetails(accounts)

    function request(mode) {
        if (activeSource.length > 0) {
            queuedMode = Panel.nextQueuedMode(queuedMode, mode);
            return;
        }
        const command = Panel.buildCommand(orkCommand, mode);
        activeSource = command;
        if (mode !== "cached") {
            lastDueSec = Date.now() / 1000;
        }
        watchdog.restart();
        runner.connectSource(command);
    }

    function resetText(windowData) {
        if (windowData.awaitingRefresh) {
            return "Reset due; awaiting refresh";
        }
        if (!windowData.resets) {
            return "";
        }
        return "Resets " + new Date(windowData.resets * 1000).toLocaleString(Qt.locale(), Locale.ShortFormat);
    }

    function creditLine(credits) {
        if (!credits) {
            return "";
        }
        if (!credits.resets) {
            return credits.text + " left";
        }
        const resetDate = new Date(credits.resets * 1000).toLocaleDateString(Qt.locale(), Locale.ShortFormat);
        return credits.text + " left · resets " + resetDate;
    }

    function footerLine() {
        if (updatedAtMs > 0) {
            return "Updated " + new Date(updatedAtMs).toLocaleTimeString();
        }
        return accounts.length === 0 && model ? "No accounts" : "Reading quotas…";
    }

    function quotaColor(windowData) {
        if (windowData.level === "out") {
            return Kirigami.Theme.negativeTextColor;
        }
        if (windowData.level === "low" || windowData.level === "mid") {
            return Kirigami.Theme.neutralTextColor;
        }
        return windowData.level === "awaiting" ? Kirigami.Theme.disabledTextColor : Kirigami.Theme.positiveTextColor;
    }

    onExpandedChanged: {
        if (expanded && Panel.shouldRefreshOnOpen(lastDueSec, accounts, Date.now() / 1000, 120)) {
            request("due");
        }
    }

    Plasma5Support.DataSource {
        id: runner
        engine: "executable"
        connectedSources: []
        onNewData: function(sourceName, data) {
            watchdog.stop();
            disconnectSource(sourceName);
            root.activeSource = "";
            if (data["exit code"] !== 0) {
                root.failure = String(data.stderr || "").trim() || "Could not run ork quota.";
            } else {
                try {
                    root.model = Quota.parseReport(data.stdout, Math.floor(Date.now() / 1000));
                    root.updatedAtMs = Date.now();
                    root.failure = "";
                } catch (error) {
                    root.failure = "Could not read quota output: " + error.message;
                }
            }
            if (root.queuedMode.length > 0) {
                const nextMode = root.queuedMode;
                root.queuedMode = "";
                root.request(nextMode);
            }
        }
    }

    Timer {
        id: watchdog
        interval: 180000
        repeat: false
        onTriggered: {
            if (!root.activeSource.length) {
                return;
            }
            runner.disconnectSource(root.activeSource);
            root.activeSource = "";
            root.failure = "ork quota timed out.";
        }
    }

    Timer {
        interval: 120000
        repeat: true
        running: true
        onTriggered: root.request("due")
    }

    Component.onCompleted: {
        queuedMode = "due";
        request("cached");
    }

    compactRepresentation: PlasmaComponents.ToolButton {
        icon.name: root.iconOnly ? "office-chart-bar" : ""
        text: root.iconOnly ? "" : root.summary
        display: root.iconOnly ? QQC2.AbstractButton.IconOnly : QQC2.AbstractButton.TextOnly
        font.bold: true
        Accessible.name: "Ork Quota: " + root.summary
        Layout.minimumWidth: root.vertical || root.iconOnly ? 0 : implicitWidth
        Layout.preferredWidth: implicitWidth
        onClicked: root.expanded = !root.expanded
    }

    fullRepresentation: ColumnLayout {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 15
        Layout.preferredWidth: Kirigami.Units.gridUnit * 18
        Layout.minimumHeight: Kirigami.Units.gridUnit * 12
        Layout.preferredHeight: Kirigami.Units.gridUnit * (root.openAccount ? 22 : 14)
        spacing: Kirigami.Units.smallSpacing

        RowLayout {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.smallSpacing
            Kirigami.Heading {
                text: "Ork Quota"
                level: 3
                Layout.fillWidth: true
            }
            QQC2.BusyIndicator {
                running: root.refreshing
                visible: running
                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                implicitHeight: implicitWidth
            }
            PlasmaComponents.ToolButton {
                icon.name: root.iconOnly ? "view-visible" : "office-chart-bar"
                text: root.iconOnly ? "Show Numbers" : "Icon Only"
                onClicked: root.iconOnly = !root.iconOnly
            }
            PlasmaComponents.ToolButton {
                icon.name: "view-refresh"
                text: "Refresh"
                enabled: !root.refreshing
                onClicked: root.request("refresh")
            }
        }

        QQC2.ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentWidth: availableWidth
            QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff
            ColumnLayout {
                width: parent.width
                spacing: Kirigami.Units.smallSpacing
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    Layout.margins: Kirigami.Units.largeSpacing
                    visible: root.failure.length > 0
                    text: root.failure + (root.model ? " Showing previous reading." : "")
                    color: Kirigami.Theme.negativeTextColor
                    wrapMode: Text.Wrap
                }
                Repeater {
                    model: root.accounts
                    delegate: ColumnLayout {
                        id: section
                        required property var modelData
                        readonly property bool detailsOpen: root.openAccount === modelData.id
                        readonly property bool hasPrevious: modelData.windows.length > 0 || Boolean(modelData.credits)
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.smallSpacing
                        Layout.rightMargin: Kirigami.Units.smallSpacing
                        spacing: Kirigami.Units.smallSpacing
                        QQC2.ItemDelegate {
                            Layout.fillWidth: true
                            text: section.modelData.label
                            highlighted: section.detailsOpen
                            Accessible.name: text + " · " + section.modelData.reading
                            onClicked: root.openAccount = section.detailsOpen ? "" : section.modelData.id
                            contentItem: RowLayout {
                                PlasmaComponents.Label {
                                    Layout.fillWidth: true
                                    elide: Text.ElideRight
                                    text: section.modelData.label + (section.modelData.plan ? "  " + section.modelData.plan : "")
                                }
                                PlasmaComponents.Label {
                                    text: section.modelData.reading
                                    font.bold: true
                                }
                                Kirigami.Icon {
                                    source: section.detailsOpen ? "go-up-symbolic" : "go-down-symbolic"
                                    implicitHeight: Kirigami.Units.iconSizes.small
                                    implicitWidth: implicitHeight
                                }
                            }
                        }
                        PlasmaComponents.Label {
                            Layout.fillWidth: true
                            visible: section.detailsOpen && section.modelData.stale
                            wrapMode: Text.Wrap
                            color: Kirigami.Theme.neutralTextColor
                            text: (section.modelData.problem || "Quota unavailable")
                                + (section.hasPrevious ? " (showing previous reading)" : "")
                        }
                        Repeater {
                            model: section.detailsOpen ? section.modelData.windows : []
                            delegate: ColumnLayout {
                                id: windowRow
                                required property var modelData
                                Layout.fillWidth: true
                                spacing: 2
                                RowLayout {
                                    Layout.fillWidth: true
                                    PlasmaComponents.Label {
                                        Layout.fillWidth: true
                                        text: windowRow.modelData.label
                                        elide: Text.ElideRight
                                    }
                                    PlasmaComponents.Label {
                                        text: windowRow.modelData.exhausted
                                            ? "used up"
                                            : Math.floor(windowRow.modelData.remainingPct) + "% left"
                                        color: root.quotaColor(windowRow.modelData)
                                        font.bold: true
                                    }
                                }
                                PlasmaComponents.Label {
                                    readonly property string resetLabel: root.resetText(windowRow.modelData)
                                    Layout.fillWidth: true
                                    visible: resetLabel.length > 0
                                    text: resetLabel
                                    opacity: 0.7
                                    wrapMode: Text.Wrap
                                }
                                PlasmaComponents.Label {
                                    Layout.fillWidth: true
                                    visible: Boolean(windowRow.modelData.paceNote)
                                    text: windowRow.modelData.paceNote || ""
                                    opacity: 0.8
                                    wrapMode: Text.Wrap
                                }
                                PlasmaComponents.Label {
                                    Layout.fillWidth: true
                                    visible: Boolean(windowRow.modelData.blockedBy)
                                    text: "Unusable until the " + (windowRow.modelData.blockedBy || "") + " limit resets"
                                    color: Kirigami.Theme.negativeTextColor
                                    wrapMode: Text.Wrap
                                }
                            }
                        }
                        PlasmaComponents.Label {
                            readonly property var credits: section.modelData.credits
                            Layout.fillWidth: true
                            visible: section.detailsOpen && Boolean(credits)
                            wrapMode: Text.Wrap
                            text: root.creditLine(credits)
                        }
                        Repeater {
                            model: section.detailsOpen ? section.modelData.details : []
                            delegate: PlasmaComponents.Label {
                                required property string modelData
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                text: modelData
                                opacity: 0.8
                            }
                        }
                        Kirigami.Separator {
                            Layout.fillWidth: true
                        }
                    }
                }
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    Layout.margins: Kirigami.Units.largeSpacing
                    opacity: 0.7
                    text: root.footerLine()
                }
            }
        }
    }
}
