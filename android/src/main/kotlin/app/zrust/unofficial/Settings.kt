package app.zrust.unofficial

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Pictures, restoring a backup and logging out. Notifications, the lock and updates have their own files. */
class SettingsState(hidesStrangers: Boolean = false, private val saveHidesStrangers: (Boolean) -> Unit = {}) {
    /** Only friends have a picture. Stays when the user logs out. */
    var hidesStrangers by mutableStateOf(hidesStrangers)
        private set
    var loggingOut by mutableStateOf(false)
        private set
    var restoreOpen by mutableStateOf(false)
        private set

    /** Null until the core has looked it up. */
    var needsCode by mutableStateOf<Boolean?>(null)

    /** Kept in memory only, and only while the restore part is open. */
    var code by mutableStateOf("")

    /** Only for `AppState`, which tells the core too. */
    fun hideStrangers(on: Boolean) {
        hidesStrangers = on
        saveHidesStrangers(on)
    }

    fun openRestore(open: Boolean) {
        restoreOpen = open
        needsCode = null
        code = ""
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.LoggingOut -> loggingOut = event.on
            Event.SignedOut -> openRestore(false)
            else -> {}
        }
    }
}

fun settingsState(context: Context): SettingsState {
    val settings = context.getSharedPreferences("pictures", Context.MODE_PRIVATE)
    return SettingsState(settings.getBoolean("hide_strangers", false)) { settings.edit { putBoolean("hide_strangers", it) } }
}

/** The rows of the settings, in their order. Each opens a page. A switch for "seen" receipts is not decided. */
enum class SettingsPage(@StringRes val title: Int, val icon: ImageVector) {
    APPEARANCE(R.string.settings, Symbols.sticker),
    NOTIFICATIONS(R.string.notifications, Symbols.bell),
    LOCK(R.string.app_lock, Symbols.lock),
    CALLS(R.string.calls, Symbols.call),
    PICTURES(R.string.profile_pictures, Symbols.person),
    BACKUP(R.string.backup, Symbols.backup),
    UPDATES(R.string.updates, Symbols.download),
    ABOUT(R.string.about, Symbols.about),
    LOG_OUT(R.string.log_out, Symbols.logOut),
}

@Composable
fun SettingsScreen(state: AppState) {
    val settings = state.settings
    val tg = LocalTelegram.current
    val colors = MaterialTheme.colorScheme
    var page by rememberSaveable { mutableStateOf<SettingsPage?>(null) }
    val back = {
        when {
            settings.restoreOpen -> settings.openRestore(false)
            page != null -> page = null
            else -> state.back()
        }
    }
    BackHandler(onBack = back)
    Column(Modifier.fillMaxSize().background(colors.surfaceContainer)) {
        // Telegram iOS navigation bar
        Column(Modifier.fillMaxWidth().background(tg.headerBg)) {
            Box(Modifier.fillMaxWidth().screenPadding().padding(horizontal = 4.dp, vertical = 4.dp)) {
                CompositionLocalProvider(LocalContentColor provides tg.headerAccent) {
                    BackButton(back)
                }
                Text(
                    if (page == SettingsPage.APPEARANCE) "Giao diện & Hình nền" else stringResource(page?.title ?: R.string.settings),
                    Modifier.align(Alignment.Center).semantics { heading() },
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        }
        // On every page but the question, because an answer can come after the user left the page of its button.
        if (state.status.isNotEmpty() && page != SettingsPage.LOG_OUT) {
            StatusText(state, Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
        }
        // A page starts at its top.
        key(page) {
            Column(
                Modifier
                    .verticalScroll(rememberScrollState())
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                    .padding(horizontal = 16.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                when (page) {
                    null -> Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
                        Column {
                            for (row in SettingsPage.entries) {
                                val loggingOut = row == SettingsPage.LOG_OUT && settings.loggingOut
                                if (row.ordinal > 0) {
                                    HorizontalDivider(Modifier.padding(start = 58.dp), thickness = 0.5.dp, color = tg.divider)
                                }
                                PageRow(
                                    row.icon,
                                    settingsIconColor(row),
                                    if (row == SettingsPage.APPEARANCE) "Giao diện & Hình nền" else stringResource(if (loggingOut) R.string.logging_out else row.title),
                                    !loggingOut,
                                ) { page = row }
                            }
                        }
                    }
                    SettingsPage.APPEARANCE -> AppearanceSettings()
                    SettingsPage.NOTIFICATIONS -> NotifySettings(state)
                    SettingsPage.LOCK -> LockSettings(state.lock)
                    SettingsPage.CALLS -> CallSettings(state)
                    SettingsPage.PICTURES -> Setting(
                        stringResource(R.string.stranger_pictures),
                        stringResource(R.string.stranger_pictures_note),
                        !state.settings.hidesStrangers,
                    ) { state.hideStrangers(!it) }
                    SettingsPage.BACKUP -> {
                        if (settings.restoreOpen) Restore(state)
                        WideButton(
                            stringResource(if (settings.restoreOpen) R.string.cancel_restore else R.string.restore_backup),
                            { settings.openRestore(!settings.restoreOpen) },
                            enabled = !state.busy && !settings.loggingOut,
                        )
                    }
                    SettingsPage.UPDATES -> UpdateSettings(state.update)
                    SettingsPage.ABOUT -> Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
                        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            for (text in listOf(R.string.no_trackers, R.string.contacts, R.string.account_warning)) {
                                Text(stringResource(text), fontSize = 15.sp, lineHeight = 21.sp)
                            }
                        }
                    }
                    SettingsPage.LOG_OUT -> {
                        Text(stringResource(R.string.log_out_question), fontSize = 17.sp)
                        fun logOut(deleteMessages: Boolean) {
                            page = null
                            state.core.logOut(deleteMessages)
                        }
                        WideButton(stringResource(R.string.log_out), { logOut(false) }, primary = true)
                        WideButton(stringResource(R.string.log_out_and_delete), { logOut(true) })
                        WideButton(stringResource(R.string.stay_signed_in), { page = null })
                    }
                }
            }
        }
    }
}

private fun settingsIconColor(page: SettingsPage) = when (page) {
    SettingsPage.APPEARANCE -> Color(0xFF007AFF)
    SettingsPage.NOTIFICATIONS -> Color(0xFFFF3B30)
    SettingsPage.LOCK -> Color(0xFF8E8E93)
    SettingsPage.CALLS -> Color(0xFF34C759)
    SettingsPage.PICTURES -> Color(0xFF007AFF)
    SettingsPage.BACKUP -> Color(0xFF5856D6)
    SettingsPage.UPDATES -> Color(0xFF5AC8FA)
    SettingsPage.ABOUT -> Color(0xFFFF9500)
    SettingsPage.LOG_OUT -> Color(0xFFFF3B30)
}

@Composable
private fun AppearanceSettings() {
    val appearance = LocalAppearance.current
    val colors = MaterialTheme.colorScheme
    val tg = LocalTelegram.current
    val dark = appearance.themeMode == ThemeMode.DARK ||
        (appearance.themeMode == ThemeMode.SYSTEM && androidx.compose.foundation.isSystemInDarkTheme())

    Text("CHẾ ĐỘ SÁNG / TỐI", color = colors.onSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
        Column {
            ThemeMode.entries.forEachIndexed { idx, mode ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { appearance.setTheme(mode) }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(mode.label, Modifier.weight(1f), fontSize = 16.sp)
                    RadioButton(appearance.themeMode == mode, onClick = null)
                }
                if (idx < ThemeMode.entries.lastIndex) {
                    HorizontalDivider(Modifier.padding(start = 16.dp), thickness = 0.5.dp, color = tg.divider)
                }
            }
        }
    }

    Text("HÌNH NỀN TRÒ CHUYỆN", color = colors.onSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
        FlowRow(
            Modifier.fillMaxWidth().padding(16.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            CHAT_WALLPAPERS.forEachIndexed { idx, wp ->
                val selected = appearance.wallpaper == idx
                val swatch = if (dark) wp.dark else wp.light
                Column(
                    Modifier.clickable { appearance.setChatWallpaper(idx) },
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Box(
                        Modifier
                            .size(48.dp)
                            .clip(CircleShape)
                            .background(swatch)
                            .border(if (selected) 3.dp else 1.dp, if (selected) colors.primary else tg.divider, CircleShape),
                    )
                    Text(
                        wp.name,
                        fontSize = 12.sp,
                        color = if (selected) colors.primary else colors.onSurfaceVariant,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
    }

    Text("CỠ CHỮ TIN NHẮN", color = colors.onSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
        Column {
            MessageFontSize.entries.forEachIndexed { idx, sz ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { appearance.setMessageFontSize(sz) }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(sz.label, Modifier.weight(1f), fontSize = sz.sp.sp)
                    RadioButton(appearance.fontSize == sz, onClick = null)
                }
                if (idx < MessageFontSize.entries.lastIndex) {
                    HorizontalDivider(Modifier.padding(start = 16.dp), thickness = 0.5.dp, color = tg.divider)
                }
            }
        }
    }
}

@Composable
private fun PageRow(icon: ImageVector, iconBg: Color, name: String, enabled: Boolean, onClick: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 54.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(30.dp).clip(RoundedCornerShape(7.dp)).background(iconBg),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, Modifier.size(18.dp), tint = Color.White)
        }
        Text(name, Modifier.weight(1f), fontSize = 16.sp, fontWeight = FontWeight.Normal)
        Icon(Symbols.forward, contentDescription = null, Modifier.size(18.dp), tint = quiet)
    }
}

@Composable
private fun Restore(state: AppState) {
    val settings = state.settings
    LaunchedEffect(Unit) {
        settings.needsCode = withContext(Dispatchers.IO) { state.core.backupNeedsCode() }
    }
    val needsCode = settings.needsCode ?: return
    val ready = !state.busy && !settings.loggingOut && (!needsCode || settings.code.isNotBlank())
    // Zalo counts wrong codes, so a code is sent once and then forgotten.
    val restore = {
        if (ready) {
            val code = settings.code
            settings.openRestore(false)
            state.core.restoreBackup(code)
        }
    }
    Text(stringResource(if (needsCode) R.string.restore_with_code else R.string.restore_without_code))
    Text(stringResource(R.string.restore_scope))
    if (needsCode) {
        OutlinedTextField(
            value = settings.code,
            onValueChange = { settings.code = it },
            modifier = Modifier.fillMaxWidth(),
            enabled = !state.busy,
            label = { Text(stringResource(R.string.access_code)) },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { restore() }),
        )
    }
    WideButton(stringResource(R.string.restore), restore, primary = true, enabled = ready)
}
