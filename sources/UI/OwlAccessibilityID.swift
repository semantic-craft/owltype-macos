import Foundation

enum OwlAccessibilityID {
  enum Settings {
    static let window = "OwlSettingsView"
    static let engineFooter = "settings.engineFooter"
    static let statusLine = "settings.statusLine"

    static var sidebarPrefix: String { "settings.sidebar." }
    static func sidebar(_ pageRawValue: String) -> String { "\(sidebarPrefix)\(pageRawValue)" }
    static func schemaRow(_ schemaID: String) -> String { "settings.schema.\(schemaID)" }
  }

  enum Keyboard {
    static let tabs = "keyboard.tabs"
    static let applyFailure = "keyboard.applyFailure"
    static let dictPackStatus = "keyboard.dictPackStatus"
    static let doublePinyinPicker = "keyboard.doublePinyinPicker"
    static let wubiSchemePicker = "keyboard.wubiSchemePicker"
    static let rememberAppMode = "settings.rememberAppMode"
    static let manageAppMemory = "settings.manageAppMemory"
    static let appMemoryDone = "keyboard.appMemory.done"
    static let defaultAsciiMode = "keyboard.defaultAsciiMode"
    static let defaultTraditional = "keyboard.defaultTraditional"
    static let defaultFullShape = "keyboard.defaultFullShape"
    static let manageAppEnglish = "keyboard.manageAppEnglish"
    static let appEnglishAdd = "keyboard.appEnglish.add"
    static let appEnglishDone = "keyboard.appEnglish.done"
    static let fuzzySummary = "keyboard.fuzzySummary"
    static let fuzzyOpen = "keyboard.fuzzyOpen"
    static let fuzzyDone = "keyboard.fuzzy.done"
    static let keyboardRerank = "keyboard.rerank.keyboard"
    static let keyboardRerankStatus = "keyboard.rerank.keyboardStatus"
    static let settledRerank = "keyboard.rerank.settled"
    static let settledRerankStatus = "keyboard.rerank.settledStatus"
    static let wubiCodeHint = "keyboard.wubi.codeHint"
    static let wubiZWildcard = "keyboard.wubi.zWildcard"
    static let wubiZReverseLookup = "keyboard.wubi.zReverseLookup"
    static let wubiCandidateMode = "keyboard.wubi.candidateMode"
    static let wubiAutoCommitUnique = "keyboard.wubi.autoCommitUnique"
    static let wubiFifthCodeTopCommit = "keyboard.wubi.fifthCodeTopCommit"
    static let wubiAutoClear = "keyboard.wubi.autoClear"
    static let wubiEnglishChannel = "keyboard.wubi.englishChannel"
    static let wubiUserDictLearning = "keyboard.wubi.userDictLearning"
    static let cjkPunctToggle = "keyboard.symbol.cjkPunctToggle"
    static let slashSymbolMenu = "keyboard.symbol.slashMenu"
    static let angleSymbolMenu = "keyboard.symbol.angleMenu"
    static let cjkAlnumSpacing = "keyboard.habits.cjkAlnumSpacing"
    static let smartPunctuation = "keyboard.habits.smartPunctuation"
    static let smartPunctuationRepeat = "keyboard.habits.smartPunctuationRepeat"
    static let smartPunctuationSpace = "keyboard.habits.smartPunctuationSpace"
    static let autoPairBrackets = "keyboard.habits.autoPairBrackets"
    static let candidateEmoji = "keyboard.habits.candidateEmoji"
    static let quickPhraseCandidates = "keyboard.habits.quickPhraseCandidates"

    static func tab(_ rawValue: String) -> String { "keyboard.tab.\(rawValue)" }
    static func inputMethod(_ rawValue: String) -> String { "keyboard.inputMethod.\(rawValue)" }
    static func appMemoryForget(_ bundleID: String) -> String { "keyboard.appMemory.forget.\(bundleID)" }
    static func appEnglishRemove(_ bundleID: String) -> String { "keyboard.appEnglish.remove.\(bundleID)" }
    static func fuzzyPair(_ key: String) -> String { "keyboard.fuzzy.pair.\(key)" }
    static func wubiCandidateModeOption(_ rawValue: String) -> String { "keyboard.wubi.candidateMode.\(rawValue)" }
  }

  enum Shortcuts {
    static let shiftSwitchCJK = "shortcuts.shiftSwitchCJK"
    static let goodOldCapsLock = "shortcuts.goodOldCapsLock"
    static let pageMinusEquals = "shortcuts.pageMinusEquals"
    static let pageBrackets = "shortcuts.pageBrackets"
    static let pageCommaPeriod = "shortcuts.pageCommaPeriod"
    static let select23Semicolon = "shortcuts.select23Semicolon"
    static let pinnedWordsCount = "shortcuts.pinnedWordsCount"
    static let managePinnedWords = "settings.managePinnedWords"
    static let pinnedWordsDone = "shortcuts.pinnedWords.done"

    static func unpinWord(_ id: String) -> String { "shortcuts.pinnedWords.unpin.\(id)" }
    static func hotKeyRecorder(_ slotKey: String) -> String { "shortcuts.hotkey.\(slotKey).record" }
    static func hotKeyClear(_ slotKey: String) -> String { "shortcuts.hotkey.\(slotKey).clear" }
  }

  enum Appearance {
    static let orientation = "appearance.orientation"
    static let scrollRows = "appearance.scrollRows"
    static let font = "appearance.font"
    static let downloadNotoSerifSC = "appearance.font.downloadNotoSerifSC"
    static let downloadMapleMono = "appearance.font.downloadMapleMono"
    static let fontSize = "appearance.fontSize"
    static let pageSize = "appearance.pageSize"
    static let pageSizeStatus = "appearance.pageSizeStatus"
    static let animations = "appearance.animations"
    static let showPreedit = "appearance.showPreedit"
    static let candidateFormat = "appearance.candidateFormat"
    static let showPaging = "appearance.showPaging"
    static let inlineCandidate = "appearance.inlineCandidate"
    static let notifications = "appearance.notifications"

    static func orientationOption(_ rawValue: String) -> String { "appearance.orientation.\(rawValue)" }
    static func scrollRowsOption(_ count: Int) -> String { "appearance.scrollRows.\(count)" }
    static func fontOption(_ rawValue: String) -> String { "appearance.font.option.\(rawValue)" }
    static func fontSizeOption(_ rawValue: String) -> String { "appearance.fontSize.\(rawValue)" }
    static func pageSizeOption(_ count: Int) -> String { "appearance.pageSize.\(count)" }
    static func candidateFormatOption(_ rawValue: String) -> String { "appearance.candidateFormat.\(rawValue)" }
    static func notificationsOption(_ rawValue: String) -> String { "appearance.notifications.\(rawValue)" }
  }

  enum Templates {
    static let newDraft = "template-new"
    static let panelHotkey = "template-panel-hotkey"
    static let automaticEnabled = "template-automatic-enabled"
    static let enableAutomaticAll = "template-enable-automatic-all"
    static let categoryFilter = "snippet-category-filter"
    static let searchField = "template-library-search"
    static let tagFilter = "template-tag-filter"
    static let libraryManagement = "template-library-management"
    static let importRaycast = "template-import-raycast"
    static let exportBackup = "template-export-backup"
    static let disabledAppsDisclosure = "template-disabled-apps-disclosure"
    static let pickDisabledApp = "template-pick-disabled-app"
    static let addDisabledApp = "template-add-disabled-app"
    static let automaticDisabledApp = "template-automatic-disabled-app"
    static let reviewEnable = "template-review-enable"
    static let reviewPlain = "template-review-plain"
    static let title = "template-title"
    static let pinToggle = "template-pin-toggle"
    static let categoryPrompt = "template-category-prompt"
    static let trigger = "template-trigger"
    static let triggerBadge = "template-trigger-badge"
    static let fixTriggerPrefix = "template-fix-trigger-prefix"
    static let insertParameter = "template-insert-parameter"
    static let insertClipboard = "template-insert-clipboard"
    static let insertDateQuick = "template-insert-date-quick"
    static let insertCursor = "template-insert-cursor"
    static let body = "template-body"
    static let convertBrackets = "template-convert-brackets"
    static let editorCursorPreview = "template-editor-cursor-preview"
    static let preview = "template-preview"
    static let save = "template-save"
    static let duplicate = "template-duplicate"
    static let delete = "template-delete"
    static let status = "template-status"
    static let installStarters = "template-install-starters"
    static let invocationMode = "template-invocation-mode"
    static let expansionMode = "template-expansion-mode"
    static let bodyType = "template-body-type"
    static let temporalFormat = "template-temporal-format"
    static let temporalOffset = "template-temporal-offset"
    static let insertDate = "template-insert-date"
    static let insertTime = "template-insert-time"
    static let insertDatetime = "template-insert-datetime"
    static let exposedToAgents = "template-exposed-to-agents"
    static let advancedDisclosure = "template-advanced-disclosure"
    static let raycastImportAutomatic = "raycast-import-automatic"
    static let raycastImportConfirm = "raycast-import-confirm"
    static let raycastImportCancel = "raycast-import-cancel"

    static func categoryFilterOption(_ promptOnly: Bool) -> String {
      promptOnly ? "snippet-category-filter-prompt" : "snippet-category-filter-all"
    }
    static func entryRow(_ id: String) -> String { "template-entry-\(id)" }
  }

  enum Clipboard {
    static let enabledToggle = "clipboard.enabled"
    static let captureButton = "clipboard.capture"
    static let clearButton = "clipboard.clear"
    static let status = "clipboard.status"
    static let historyEmpty = "clipboard.historyEmpty"

    static func entryRow(_ id: String) -> String { "clipboard.entry.\(id)" }
  }

  enum Skills {
    static let selectionMenuEnabled = "skills.selectionMenuEnabled"
    static let accessibilityPermission = "skills.accessibilityPermission"
    static let cloudEnabled = "skills.cloudEnabled"
    static let askAnything = "skills.skill.askAnything"
    static let sourceVerification = "skills.skill.sourceVerification"
    static let researchAssist = "skills.skill.researchAssist"
    static let publishFormatting = "skills.skill.publishFormatting"
    static let translation = "skills.skill.translation"
    static let polish = "skills.skill.polish"
    static let promptOptimize = "skills.skill.promptOptimize"
    static let goalBrief = "skills.skill.goalBrief"
  }

  // swiftlint:disable:next type_name
  enum AI {
    static let providerPreset = "ai.provider.preset"
    static let qwenWorkspaceHost = "ai.qwen.workspaceHost"
    static let qwenWorkspaceSave = "ai.qwen.workspaceSave"
    static let qwenWorkspaceKey = "ai.qwen.workspaceKey"
    static let providerEndpoint = "ai.provider.endpoint"
    static let providerModel = "ai.provider.model"
    static let providerModelMenu = "ai.provider.modelMenu"
    static let providerFetchModels = "ai.provider.fetchModels"
    static let providerCheckConnectivity = "ai.provider.checkConnectivity"
    static let providerKey = "ai.provider.key"
    static let providerPasteKey = "ai.provider.pasteKey"
    static let providerAdd = "ai.provider.add"
    static let providerSaveEdit = "ai.provider.saveEdit"
    static let providerCancelEdit = "ai.provider.cancelEdit"
    static let providerStatus = "ai.provider.status"
    static let voiceInputEnabled = "ai.voice.enabled"
    static let voiceASRPreset = "ai.voice.asrPreset"
    static let voiceASRKeyStatus = "ai.voice.asrKeyStatus"
    static let voiceASREndpoint = "ai.voice.asrEndpoint"
    static let voiceASRModel = "ai.voice.asrModel"
    static let voiceASRModelMenu = "ai.voice.asrModelMenu"
    static let voiceASRFetchModels = "ai.voice.asrFetchModels"
    static let voiceASRKey = "ai.voice.asrKey"
    static let voiceASRPasteKey = "ai.voice.asrPasteKey"
    static let voiceASRSave = "ai.voice.asrSave"
    static let voiceASRClearKey = "ai.voice.asrClearKey"
    static let voicePolishEnabled = "ai.voice.polishEnabled"
    static let aiAssociation = "ai.capability.association"
    static let aiEnglishCandidate = "ai.capability.englishCandidate"
    static let jevRerank = "ai.capability.jevRerank"
    static let aiWritingPanel = "ai.capability.writingPanel"
    static let askWebSearch = "ai.capability.askWebSearch"

    static func providerRow(_ profileID: String) -> String { "ai.provider.row.\(profileID)" }
    static func providerEdit(_ profileID: String) -> String { "ai.provider.row.\(profileID).edit" }
    static func providerDelete(_ profileID: String) -> String { "ai.provider.row.\(profileID).delete" }
  }

  enum Agent {
    static let enabledToggle = "agent.enabled"
    static let allowConfigWriteToggle = "agent.allowConfigWrite"
    static let bridgeStatus = "agent.bridgeStatus"
    static let installCLIButton = "agent.cli.install"
    static let cliInstallStatus = "agent.cli.status"
    static let clearLog = "agent.log.clear"
    static let status = "agent.status"

    static var templateExposurePrefix: String { "agent-template-" }
    static func templateExposure(_ id: String) -> String { "\(templateExposurePrefix)\(id)" }
    static func copySnippet(_ id: String) -> String { "agent-copy-\(id)" }
  }

  enum Skin {
    static let appearance = "skin.appearance"

    static func skinCard(_ rawValue: String) -> String { "skin.card.\(rawValue)" }
    static func appearanceOption(_ rawValue: String) -> String { "skin.appearance.\(rawValue)" }
  }

  enum Diagnostics {
    static let summaryCode = "diagnostics.summary.code"
    static let makeDefault = "diagnostics.makeDefault"
    static let makeDefaultStatus = "diagnostics.makeDefault.status"
    static let refresh = "diagnostics.refresh"
    static let exportBundle = "diagnostics.exportBundle"

    static func layerRow(_ rawValue: String) -> String { "diagnostics.layer.\(rawValue)" }
  }

  enum About {
    static let appVersion = "about.version"
    static let buildIdentity = "about.buildIdentity"
    static let engineVersion = "about.engineVersion"
    static let schemaCount = "about.schemaCount"
    static let currentInputSource = "about.currentInputSource"
    static let checkForUpdates = "about.checkForUpdates"
    static let deploy = "about.action.deploy"
    static let resetUserDict = "about.action.resetUserDict"
    static let configFolder = "about.action.configFolder"
    static let logs = "about.action.logs"
    static let onboarding = "about.action.onboarding"
  }

  enum Onboarding {
    static let stepper = "onboarding.stepper"
    static let enableStatus = "onboarding.enableStatus"
    static let recheckEnabled = "onboarding.recheckEnabled"
    static let openInputSettings = "onboarding.openInputSettings"
    static let practiceInput = "onboarding.practice.input"
    static let practiceSourceStatus = "onboarding.practice.sourceStatus"
    static let practiceResult = "onboarding.practice.result"
    static let practiceReset = "onboarding.practice.reset"
    static let primaryButton = "onboarding.primary"
    static let backButton = "onboarding.back"
    static let skipButton = "onboarding.skip"
    static let tryLaterButton = "onboarding.tryLater"

    static func schemeCard(_ code: String) -> String { "onboarding.scheme.\(code)" }
  }

  enum CandidatePanel {
    static let preeditHeader = "candidate-panel-preedit"
    static let expandToggle = "candidate-panel-expand"
    static let pagePrevious = "candidate-page-previous"
    static let pageCurrent = "candidate-page-current"
    static let pageNext = "candidate-page-next"

    static func currentCandidate(_ id: Int) -> String { "current-candidate-\(id)" }
    static func scrollCandidate(_ id: Int) -> String { "scroll-candidate-\(id)" }
    static func verticalCandidate(_ id: Int) -> String { "vertical-candidate-\(id)" }
  }

  enum StatusBar {
    static let schema = "statusBar.schema"
    static let language = "statusBar.language"
    static let punctuation = "statusBar.punctuation"
    static let fullShape = "statusBar.fullShape"
    static let traditional = "statusBar.traditional"
    static let settings = "statusBar.settings"
  }

  enum StatusHUD {
    static let toast = "statusHUD.toast"
  }

  enum VoiceCapsule {
    static let panel = "voiceCapsule.panel"
  }

  enum AIWindow {
    static let routeSeal = "aiWindow.routeSeal"
    static let composerInput = "aiWindow.composer.input"
    static let composerSend = "aiWindow.composer.send"
    static let composerRemoveTask = "aiWindow.composer.removeTask"
    static let writeback = "aiWindow.action.writeback"
    static let copy = "aiWindow.action.copy"
    static let copyAndClose = "aiWindow.action.copyAndClose"
    static let regenerate = "aiWindow.action.regenerate"
    static let stop = "aiWindow.action.stop"
    static let newConversation = "aiWindow.action.newConversation"
    static let close = "aiWindow.action.close"
    static let polishRetry = "aiWindow.polish.retry"
    static let polishRegenerate = "aiWindow.polish.regenerate"
    static let quickReplyRetry = "aiWindow.quickReply.retry"
    static let quickReplyRegenerate = "aiWindow.quickReply.regenerate"

    static func modeTab(_ id: String) -> String { "aiWindow.mode.\(id)" }
    static func skillChip(_ rawValue: String) -> String { "aiWindow.skill.\(rawValue)" }
    static func polishStyle(_ id: String) -> String { "aiWindow.polish.style.\(id)" }
    static func polishCardCopy(_ index: Int) -> String { "aiWindow.polish.card.\(index).copy" }
    static func polishCardChoose(_ index: Int) -> String { "aiWindow.polish.card.\(index).choose" }
    static func quickReplyTemplate(_ id: String) -> String { "aiWindow.quickReply.template.\(id)" }
    static func quickReplyChoose(_ index: Int) -> String { "aiWindow.quickReply.card.\(index).choose" }
  }

  enum VerificationReceipt {
    static let close = "verificationReceipt.close"
    static let seal = "verificationReceipt.seal"
    static let cancelAll = "verificationReceipt.cancelAll"
    static let summaryCounts = "verificationReceipt.summaryCounts"
    static let verifyAll = "verificationReceipt.verifyAll"
    static let openAllManual = "verificationReceipt.openAllManual"
    static let copySummary = "verificationReceipt.copySummary"

    static func anchorStatus(_ id: String) -> String { "verificationReceipt.anchor.\(id).status" }
    static func anchorVerify(_ id: String) -> String { "verificationReceipt.anchor.\(id).verify" }
    static func anchorCopyQuery(_ id: String) -> String { "verificationReceipt.anchor.\(id).copyQuery" }
    static func anchorJump(_ id: String) -> String { "verificationReceipt.anchor.\(id).jump" }
    static func anchorCancel(_ id: String) -> String { "verificationReceipt.anchor.\(id).cancel" }
    static func anchorConfirm(_ id: String) -> String { "verificationReceipt.anchor.\(id).confirm" }
    static func anchorManualFallback(_ id: String) -> String { "verificationReceipt.anchor.\(id).manualFallback" }
    static func anchorDisclosure(_ id: String) -> String { "verificationReceipt.anchor.\(id).disclosure" }
  }

  enum EmojiPanel {
    static let close = "emojiPanel.close"
    static let toast = "emojiPanel.toast"

    static func categoryTab(_ id: String) -> String { "emojiPanel.tab.\(id)" }
    static func glyph(_ char: String) -> String { "emojiPanel.glyph.\(char)" }
    static func recentGlyph(_ char: String) -> String { "emojiPanel.recent.\(char)" }
  }

  enum TemplatePicker {
    static let scopePicker = "templatePicker.scope"
    static let tagPicker = "templatePicker.tag"
    static let close = "templatePicker.close"
    static let search = "template-search"
    static let fullPreview = "template-full-preview"
    static let openResultPreview = "template-open-result-preview"
    static let insert = "templatePicker.insert"

    static func row(_ id: String) -> String { "templatePicker.row.\(id)" }
  }

  enum PromptFill {
    static let continueEmptyClipboard = "template-continue-empty-clipboard"
    static let missingClipboard = "template-missing-clipboard"
    static let preservationOutcome = "template-preservation-outcome"
    static let cursorPreview = "template-cursor-preview"
    static let deliveryOutcome = "template-delivery-outcome"
    static let resultPreview = "template-result-preview"
    static let copyStatus = "template-copy-status"
    static let copyResult = "template-copy-result"
    static let cancel = "promptFill.cancel"
    static let confirm = "promptFill.confirm"

    static func parameterField(_ key: String) -> String { "promptFill.param.\(key)" }
  }

  enum DeliveryPanel {
    static let heading = "agent-delivery-heading"
    static let target = "agent-delivery-target"
    static let textView = "agent-delivery-text"
    static let confirm = "agent-delivery-confirm"
    static let cancel = "agent-delivery-cancel"
  }
}

extension OwlAccessibilityID {
  static let allStaticIdentifiers: [String] = [
    Settings.window,
    Settings.engineFooter,
    Settings.statusLine,
    Keyboard.tabs,
    Keyboard.applyFailure,
    Keyboard.dictPackStatus,
    Keyboard.doublePinyinPicker,
    Keyboard.wubiSchemePicker,
    Keyboard.rememberAppMode,
    Keyboard.manageAppMemory,
    Keyboard.appMemoryDone,
    Keyboard.defaultAsciiMode,
    Keyboard.defaultTraditional,
    Keyboard.defaultFullShape,
    Keyboard.manageAppEnglish,
    Keyboard.appEnglishAdd,
    Keyboard.appEnglishDone,
    Keyboard.fuzzySummary,
    Keyboard.fuzzyOpen,
    Keyboard.fuzzyDone,
    Keyboard.keyboardRerank,
    Keyboard.keyboardRerankStatus,
    Keyboard.settledRerank,
    Keyboard.settledRerankStatus,
    Keyboard.wubiCodeHint,
    Keyboard.wubiZWildcard,
    Keyboard.wubiZReverseLookup,
    Keyboard.wubiCandidateMode,
    Keyboard.wubiAutoCommitUnique,
    Keyboard.wubiFifthCodeTopCommit,
    Keyboard.wubiAutoClear,
    Keyboard.wubiEnglishChannel,
    Keyboard.wubiUserDictLearning,
    Keyboard.cjkPunctToggle,
    Keyboard.slashSymbolMenu,
    Keyboard.angleSymbolMenu,
    Keyboard.cjkAlnumSpacing,
    Keyboard.smartPunctuation,
    Keyboard.smartPunctuationRepeat,
    Keyboard.smartPunctuationSpace,
    Keyboard.autoPairBrackets,
    Keyboard.candidateEmoji,
    Keyboard.quickPhraseCandidates,
    Shortcuts.shiftSwitchCJK,
    Shortcuts.goodOldCapsLock,
    Shortcuts.pageMinusEquals,
    Shortcuts.pageBrackets,
    Shortcuts.pageCommaPeriod,
    Shortcuts.select23Semicolon,
    Shortcuts.pinnedWordsCount,
    Shortcuts.managePinnedWords,
    Shortcuts.pinnedWordsDone,
    Appearance.orientation,
    Appearance.scrollRows,
    Appearance.font,
    Appearance.downloadNotoSerifSC,
    Appearance.downloadMapleMono,
    Appearance.fontSize,
    Appearance.pageSize,
    Appearance.pageSizeStatus,
    Appearance.animations,
    Appearance.showPreedit,
    Appearance.candidateFormat,
    Appearance.showPaging,
    Appearance.inlineCandidate,
    Appearance.notifications,
    Templates.newDraft,
    Templates.panelHotkey,
    Templates.automaticEnabled,
    Templates.enableAutomaticAll,
    Templates.categoryFilter,
    Templates.searchField,
    Templates.tagFilter,
    Templates.libraryManagement,
    Templates.importRaycast,
    Templates.exportBackup,
    Templates.disabledAppsDisclosure,
    Templates.pickDisabledApp,
    Templates.addDisabledApp,
    Templates.automaticDisabledApp,
    Templates.reviewEnable,
    Templates.reviewPlain,
    Templates.title,
    Templates.pinToggle,
    Templates.categoryPrompt,
    Templates.trigger,
    Templates.triggerBadge,
    Templates.fixTriggerPrefix,
    Templates.insertParameter,
    Templates.insertClipboard,
    Templates.insertDateQuick,
    Templates.insertCursor,
    Templates.body,
    Templates.convertBrackets,
    Templates.editorCursorPreview,
    Templates.preview,
    Templates.save,
    Templates.duplicate,
    Templates.delete,
    Templates.status,
    Templates.installStarters,
    Templates.invocationMode,
    Templates.expansionMode,
    Templates.bodyType,
    Templates.temporalFormat,
    Templates.temporalOffset,
    Templates.insertDate,
    Templates.insertTime,
    Templates.insertDatetime,
    Templates.exposedToAgents,
    Templates.advancedDisclosure,
    Templates.raycastImportAutomatic,
    Templates.raycastImportConfirm,
    Templates.raycastImportCancel,
    Clipboard.enabledToggle,
    Clipboard.captureButton,
    Clipboard.clearButton,
    Clipboard.status,
    Clipboard.historyEmpty,
    Skills.selectionMenuEnabled,
    Skills.accessibilityPermission,
    Skills.cloudEnabled,
    Skills.askAnything,
    Skills.sourceVerification,
    Skills.researchAssist,
    Skills.publishFormatting,
    Skills.translation,
    Skills.polish,
    Skills.promptOptimize,
    Skills.goalBrief,
    AI.providerPreset,
    AI.qwenWorkspaceHost,
    AI.qwenWorkspaceSave,
    AI.qwenWorkspaceKey,
    AI.providerEndpoint,
    AI.providerModel,
    AI.providerModelMenu,
    AI.providerFetchModels,
    AI.providerCheckConnectivity,
    AI.providerKey,
    AI.providerPasteKey,
    AI.providerAdd,
    AI.providerSaveEdit,
    AI.providerCancelEdit,
    AI.providerStatus,
    AI.voiceInputEnabled,
    AI.voiceASRPreset,
    AI.voiceASRKeyStatus,
    AI.voiceASREndpoint,
    AI.voiceASRModel,
    AI.voiceASRModelMenu,
    AI.voiceASRFetchModels,
    AI.voiceASRKey,
    AI.voiceASRPasteKey,
    AI.voiceASRSave,
    AI.voiceASRClearKey,
    AI.voicePolishEnabled,
    AI.aiAssociation,
    AI.aiEnglishCandidate,
    AI.jevRerank,
    AI.aiWritingPanel,
    AI.askWebSearch,
    Agent.enabledToggle,
    Agent.allowConfigWriteToggle,
    Agent.bridgeStatus,
    Agent.installCLIButton,
    Agent.cliInstallStatus,
    Agent.clearLog,
    Agent.status,
    Skin.appearance,
    Diagnostics.summaryCode,
    Diagnostics.makeDefault,
    Diagnostics.makeDefaultStatus,
    Diagnostics.refresh,
    Diagnostics.exportBundle,
    About.appVersion,
    About.buildIdentity,
    About.engineVersion,
    About.schemaCount,
    About.currentInputSource,
    About.checkForUpdates,
    About.deploy,
    About.resetUserDict,
    About.configFolder,
    About.logs,
    About.onboarding,
    Onboarding.stepper,
    Onboarding.enableStatus,
    Onboarding.recheckEnabled,
    Onboarding.openInputSettings,
    Onboarding.practiceInput,
    Onboarding.practiceSourceStatus,
    Onboarding.practiceResult,
    Onboarding.practiceReset,
    Onboarding.primaryButton,
    Onboarding.backButton,
    Onboarding.skipButton,
    Onboarding.tryLaterButton,
    CandidatePanel.preeditHeader,
    CandidatePanel.expandToggle,
    CandidatePanel.pagePrevious,
    CandidatePanel.pageCurrent,
    CandidatePanel.pageNext,
    StatusBar.schema,
    StatusBar.language,
    StatusBar.punctuation,
    StatusBar.fullShape,
    StatusBar.traditional,
    StatusBar.settings,
    StatusHUD.toast,
    VoiceCapsule.panel,
    AIWindow.routeSeal,
    AIWindow.composerInput,
    AIWindow.composerSend,
    AIWindow.composerRemoveTask,
    AIWindow.writeback,
    AIWindow.copy,
    AIWindow.copyAndClose,
    AIWindow.regenerate,
    AIWindow.stop,
    AIWindow.newConversation,
    AIWindow.close,
    AIWindow.polishRetry,
    AIWindow.polishRegenerate,
    AIWindow.quickReplyRetry,
    AIWindow.quickReplyRegenerate,
    VerificationReceipt.close,
    VerificationReceipt.seal,
    VerificationReceipt.cancelAll,
    VerificationReceipt.summaryCounts,
    VerificationReceipt.verifyAll,
    VerificationReceipt.openAllManual,
    VerificationReceipt.copySummary,
    EmojiPanel.close,
    EmojiPanel.toast,
    TemplatePicker.scopePicker,
    TemplatePicker.tagPicker,
    TemplatePicker.close,
    TemplatePicker.search,
    TemplatePicker.fullPreview,
    TemplatePicker.openResultPreview,
    TemplatePicker.insert,
    PromptFill.continueEmptyClipboard,
    PromptFill.missingClipboard,
    PromptFill.preservationOutcome,
    PromptFill.cursorPreview,
    PromptFill.deliveryOutcome,
    PromptFill.resultPreview,
    PromptFill.copyStatus,
    PromptFill.copyResult,
    PromptFill.cancel,
    PromptFill.confirm,
    DeliveryPanel.heading,
    DeliveryPanel.target,
    DeliveryPanel.textView,
    DeliveryPanel.confirm,
    DeliveryPanel.cancel
  ]
}
