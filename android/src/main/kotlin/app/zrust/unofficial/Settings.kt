package app.zrust.unofficial

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Restoring a backup and logging out. Notifications, the lock and updates have their own files. */
class SettingsState {
    var loggingOut by mutableStateOf(false)
        private set
    var restoreOpen by mutableStateOf(false)
        private set

    /** Null until the core has looked it up. */
    var needsCode by mutableStateOf<Boolean?>(null)

    /** Kept in memory only, and only while the restore part is open. */
    var code by mutableStateOf("")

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

@Composable
fun SettingsScreen(state: AppState) {
    val settings = state.settings
    var confirmLogOut by rememberSaveable { mutableStateOf(false) }
    val back = {
        when {
            confirmLogOut -> confirmLogOut = false
            settings.restoreOpen -> settings.openRestore(false)
            else -> state.back()
        }
    }
    BackHandler(onBack = back)
    Column(Modifier.screenPadding().padding(start = 16.dp, top = 16.dp, end = 16.dp)) {
        // Above the list, because it answers buttons in more than one part of it.
        if (state.status.isNotEmpty() && !confirmLogOut) {
            StatusText(state, Modifier.padding(vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
        }
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                .padding(vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (confirmLogOut) {
                Text(stringResource(R.string.log_out_question), fontSize = 17.sp)
                fun logOut(deleteMessages: Boolean) {
                    confirmLogOut = false
                    state.core.logOut(deleteMessages)
                }
                WideButton(stringResource(R.string.log_out), { logOut(false) }, primary = true)
                WideButton(stringResource(R.string.log_out_and_delete), { logOut(true) })
                WideButton(stringResource(R.string.stay_signed_in), { confirmLogOut = false })
                return@Column
            }
            OwnProfile(state)
            Title(stringResource(R.string.settings))
            Section(R.string.notifications)
            NotifySettings(state)
            // A switch for "seen" receipts would be a section here; it is not decided.
            Section(R.string.app_lock)
            LockSettings(state.lock)
            Section(R.string.backup)
            if (settings.restoreOpen) Restore(state)
            WideButton(
                stringResource(if (settings.restoreOpen) R.string.cancel_restore else R.string.restore_backup),
                { settings.openRestore(!settings.restoreOpen) },
                enabled = !state.busy && !settings.loggingOut,
            )
            Section(R.string.updates)
            UpdateSettings(state.update)
            Section(R.string.about)
            for (text in listOf(R.string.no_trackers, R.string.contacts, R.string.account_warning)) Text(stringResource(text))
            Section(R.string.account)
            WideButton(
                stringResource(if (settings.loggingOut) R.string.logging_out else R.string.log_out),
                { confirmLogOut = true },
                enabled = !settings.loggingOut,
            )
        }
    }
}

@Composable
private fun OwnProfile(state: AppState) {
    val name = state.account.orEmpty()
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .clickable(role = Role.Button) { state.openProfile(OWN_PROFILE, name) }
            .padding(vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(name, size = 56.dp)
        Column {
            Text(name, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
            Text(stringResource(R.string.my_profile), color = MaterialTheme.colorScheme.primary, fontSize = 14.sp)
        }
    }
}

/** Starts a part of the settings. TalkBack can jump from one to the next. */
@Composable
private fun Section(@StringRes name: Int) {
    Text(
        stringResource(name),
        Modifier.padding(top = 12.dp).semantics { heading() },
        color = MaterialTheme.colorScheme.primary,
        fontWeight = FontWeight.SemiBold,
    )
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
