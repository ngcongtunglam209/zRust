package app.zrust.unofficial

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Restoring a backup and logging out. Notifications and updates have their own files. */
class AccountState {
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
fun AccountScreen(state: AppState) {
    val account = state.accountPage
    var confirmLogOut by rememberSaveable { mutableStateOf(false) }
    val back = {
        when {
            confirmLogOut -> confirmLogOut = false
            account.restoreOpen -> account.openRestore(false)
            else -> state.back()
        }
    }
    BackHandler(onBack = back)
    Column(Modifier.screenPadding().padding(start = 16.dp, top = 16.dp, end = 16.dp)) {
        TitleBar(stringResource(R.string.account), back)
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
            Text(
                stringResource(R.string.signed_in_as, state.account.orEmpty()),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (state.status.isNotEmpty()) {
                StatusText(state, Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            }
            WideButton(stringResource(R.string.my_profile), { state.openProfile(OWN_PROFILE, state.account.orEmpty()) })
            NotifySettings(state)
            if (account.restoreOpen) Restore(state)
            WideButton(
                stringResource(if (account.restoreOpen) R.string.cancel_restore else R.string.restore_backup),
                { account.openRestore(!account.restoreOpen) },
                enabled = !state.busy && !account.loggingOut,
            )
            WideButton(
                stringResource(if (account.loggingOut) R.string.logging_out else R.string.log_out),
                { confirmLogOut = true },
                enabled = !account.loggingOut,
            )
            UpdateSettings(state.update)
        }
    }
}

@Composable
private fun Restore(state: AppState) {
    val account = state.accountPage
    LaunchedEffect(Unit) {
        account.needsCode = withContext(Dispatchers.IO) { state.core.backupNeedsCode() }
    }
    val needsCode = account.needsCode ?: return
    val ready = !state.busy && !account.loggingOut && (!needsCode || account.code.isNotBlank())
    // Zalo counts wrong codes, so a code is sent once and then forgotten.
    val restore = {
        if (ready) {
            val code = account.code
            account.openRestore(false)
            state.core.restoreBackup(code)
        }
    }
    Text(stringResource(if (needsCode) R.string.restore_with_code else R.string.restore_without_code))
    Text(stringResource(R.string.restore_scope))
    if (needsCode) {
        OutlinedTextField(
            value = account.code,
            onValueChange = { account.code = it },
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
