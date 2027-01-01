package app.zrust.unofficial

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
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
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.delay

/** Longest side of a friend's picture in pixels, which also tells it apart from the pictures of chats. */
private const val AVATAR_SIZE = 160

/** Kept in memory only. The core wants the phone number and password again with every step. */
class SignInState(private val core: Core) {
    var phone by mutableStateOf("")
    var password by mutableStateOf("")
    var captchaAnswer by mutableStateOf("")
    var code by mutableStateOf("")

    /** The latest of these is the step that shows; without them the form does. */
    var question by mutableStateOf<Event.AskQuestion?>(null)
        private set
    /** The question stays below it, with the ways to receive a code. */
    var codeStep by mutableStateOf<Event.AskCode?>(null)
        private set
    var captcha by mutableStateOf<Pixels?>(null)
        private set
    var selected by mutableStateOf<List<Boolean>>(emptyList())
        private set

    /** Pictures of the choices by address, as they arrive. Without one, the letter stays. */
    var avatars by mutableStateOf<Map<String, ImageBitmap>>(emptyMap())
        private set

    fun onEvent(event: Event) {
        when (event) {
            is Event.AskQuestion -> {
                question = event
                selected = event.choices.map { false }
                leaveCode()
                captcha = null
                avatars = emptyMap()
                event.choices.map { it.avatarUrl }.filter { it.isNotEmpty() }.distinct()
                    .forEach { core.loadPicture(it, AVATAR_SIZE) }
            }
            is Event.Picture ->
                if (event.maxSize == AVATAR_SIZE && event.picture != null && question != null) {
                    avatars += event.url to event.picture.toImage()
                }
            is Event.ChoicesSelected -> selected = event.selected
            is Event.AskCode -> {
                codeStep = event
                code = ""
            }
            is Event.AskCaptcha -> {
                leaveCode()
                question = null
                captcha = event.picture
                captchaAnswer = ""
            }
            is Event.SignedIn -> {
                clear()
                phone = ""
            }
            Event.SignInCancelled, Event.SignedOut -> clear()
            else -> {}
        }
    }

    /** Back to the ways to receive a code. */
    fun leaveCode() {
        codeStep = null
        code = ""
    }

    private fun clear() {
        leaveCode()
        password = ""
        captchaAnswer = ""
        question = null
        captcha = null
        selected = emptyList()
        avatars = emptyMap()
    }
}

@Composable
fun SignInScreen(state: AppState) {
    val signIn = state.signIn
    val question = signIn.question
    val codeStep = signIn.codeStep
    val captcha = signIn.captcha
    var startOver by rememberSaveable { mutableStateOf(false) }
    BackHandler(question != null || captcha != null) { startOver = !startOver && !state.busy }
    when {
        question == null && captcha == null -> SignInForm(state)
        startOver -> Page {
            Text(stringResource(R.string.start_over_question), fontSize = 17.sp)
            WideButton(stringResource(R.string.continue_check), { startOver = false }, primary = true)
            WideButton(stringResource(R.string.start_over), {
                startOver = false
                state.core.cancelSignIn()
            })
        }
        codeStep != null -> Code(state, codeStep)
        question != null -> key(question) { Question(state, question) } // a reloaded list starts at its top
        captcha != null -> Captcha(state, captcha)
    }
}

private data class CountryInfo(val dial: String, val flag: String, val name: String)

private val COUNTRIES = listOf(
    CountryInfo("886", "🇹🇼", "Đài Loan"),
    CountryInfo("855", "🇰🇭", "Campuchia"),
    CountryInfo("856", "🇱🇦", "Lào"),
    CountryInfo("852", "🇭🇰", "Hồng Kông"),
    CountryInfo("84", "🇻🇳", "Việt Nam"),
    CountryInfo("81", "🇯🇵", "Nhật Bản"),
    CountryInfo("82", "🇰🇷", "Hàn Quốc"),
    CountryInfo("86", "🇨🇳", "Trung Quốc"),
    CountryInfo("65", "🇸🇬", "Singapore"),
    CountryInfo("66", "🇹🇭", "Thái Lan"),
    CountryInfo("60", "🇲🇾", "Malaysia"),
    CountryInfo("62", "🇮🇩", "Indonesia"),
    CountryInfo("63", "🇵🇭", "Philippines"),
    CountryInfo("61", "🇦🇺", "Úc"),
    CountryInfo("44", "🇬🇧", "Anh"),
    CountryInfo("33", "🇫🇷", "Pháp"),
    CountryInfo("49", "🇩🇪", "Đức"),
    CountryInfo("91", "🇮🇳", "Ấn Độ"),
    CountryInfo("1", "🇺🇸", "Mỹ / Canada"),
    CountryInfo("7", "🇷🇺", "Nga"),
)

/** Auto-detects country from a phone number (+XX, 00XX, or local 0X for Vietnam). */
private fun detectCountry(raw: String): CountryInfo? {
    val clean = raw.filter { it in '0'..'9' || it == '+' }
    if (clean.isEmpty()) return null
    val intl = when {
        clean.startsWith("+") -> clean.drop(1)
        clean.startsWith("00") -> clean.drop(2)
        clean.startsWith("0") -> return CountryInfo("84", "🇻🇳", "Việt Nam")
        else -> clean
    }
    return COUNTRIES.firstOrNull { intl.startsWith(it.dial) }
}

/** Converts +XX to 00XX and strips spaces/dashes for the Rust core. */
private fun normalizePhone(raw: String): String {
    val clean = raw.filter { it in '0'..'9' || it == '+' }
    return if (clean.startsWith("+")) "00" + clean.drop(1) else clean
}

@Composable
private fun SignInForm(state: AppState) {
    val signIn = state.signIn
    val submit = { state.core.signIn(normalizePhone(signIn.phone), signIn.password) }
    val colors = MaterialTheme.colorScheme
    val fieldShape = RoundedCornerShape(14.dp)
    val fieldColors = OutlinedTextFieldDefaults.colors(
        focusedContainerColor = colors.surface,
        unfocusedContainerColor = colors.surface,
        focusedBorderColor = colors.primary,
        unfocusedBorderColor = colors.outlineVariant,
    )
    val country = remember(signIn.phone) { detectCountry(signIn.phone) }
    var showPassword by rememberSaveable { mutableStateOf(false) }

    Column(
        Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .bottomPadding(),
    ) {
        // Curved Telegram-blue hero banner with new zrust Z-bubble logo
        Column(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(bottomStart = 32.dp, bottomEnd = 32.dp))
                .background(Brush.verticalGradient(listOf(Color(0xFF2AABEE), Color(0xFF1B75D0))))
                .screenPadding()
                .padding(horizontal = 24.dp, vertical = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                Modifier
                    .size(84.dp)
                    .clip(CircleShape)
                    .background(Color.White.copy(alpha = 0.18f))
                    .border(2.dp, Color.White.copy(alpha = 0.45f), CircleShape),
                contentAlignment = Alignment.Center,
            ) {
                Image(
                    painterResource(R.drawable.ic_launcher_foreground),
                    contentDescription = null,
                    Modifier.size(80.dp),
                )
            }
            Text(
                stringResource(R.string.app_name),
                Modifier.semantics { heading() },
                color = Color.White,
                fontSize = 30.sp,
                lineHeight = 36.sp,
                fontWeight = FontWeight.Bold,
            )
            Text(
                stringResource(R.string.unofficial_client),
                color = Color.White.copy(alpha = 0.85f),
                fontSize = 14.sp,
                textAlign = TextAlign.Center,
            )
        }

        // Elevated login card
        Surface(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 20.dp),
            shape = RoundedCornerShape(22.dp),
            color = colors.surfaceContainer,
            shadowElevation = 4.dp,
        ) {
            Column(
                Modifier.padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        stringResource(R.string.sign_in),
                        fontSize = 18.sp,
                        fontWeight = FontWeight.Bold,
                        color = colors.onSurface,
                    )
                    Surface(
                        shape = RoundedCornerShape(20.dp),
                        color = if (country != null) colors.primary.copy(alpha = 0.12f) else colors.surface,
                        border = BorderStroke(1.dp, if (country != null) colors.primary.copy(alpha = 0.35f) else colors.outlineVariant),
                    ) {
                        Text(
                            if (country != null) "${country.flag} ${country.name} (+${country.dial})" else "🌐 Quốc gia",
                            Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = if (country != null) colors.primary else colors.onSurfaceVariant,
                        )
                    }
                }

                OutlinedTextField(
                    value = signIn.phone,
                    onValueChange = { signIn.phone = it },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !state.busy,
                    shape = fieldShape,
                    colors = fieldColors,
                    label = { Text(stringResource(R.string.phone_number)) },
                    placeholder = { Text("0912 345 678 hoặc +84...") },
                    supportingText = { Text(stringResource(R.string.phone_abroad)) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone, imeAction = ImeAction.Next),
                )
                OutlinedTextField(
                    value = signIn.password,
                    onValueChange = { signIn.password = it },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !state.busy,
                    shape = fieldShape,
                    colors = fieldColors,
                    label = { Text(stringResource(R.string.password)) },
                    singleLine = true,
                    visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                    trailingIcon = {
                        TextButton({ showPassword = !showPassword }) {
                            Text(if (showPassword) "Ẩn" else "Hiện", fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                        }
                    },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { submit() }),
                )
                SignInStatus(state)
                Button(
                    onClick = submit,
                    modifier = Modifier.fillMaxWidth().height(52.dp),
                    enabled = !state.busy && signIn.phone.isNotBlank() && signIn.password.isNotEmpty(),
                    shape = fieldShape,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = colors.primary,
                        contentColor = Color.White,
                        disabledContainerColor = colors.primary.copy(alpha = 0.35f),
                        disabledContentColor = Color.White.copy(alpha = 0.85f),
                    ),
                ) {
                    Text(
                        stringResource(if (state.busy) R.string.signing_in else R.string.sign_in),
                        fontSize = 16.sp,
                        fontWeight = FontWeight.Bold,
                    )
                }
            }
        }

        Text(
            "${stringResource(R.string.no_trackers)}\n${stringResource(R.string.account_warning)}",
            Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 4.dp),
            fontSize = 12.sp,
            lineHeight = 17.sp,
            color = colors.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun Question(state: AppState, question: Event.AskQuestion) {
    val selected = state.signIn.selected
    val isTwoStep = question.title == "Two-step verification"
    val colors = MaterialTheme.colorScheme
    BoxWithConstraints(Modifier.screenPadding()) {
        // The answer button stays in sight, unless it would leave no room for the list.
        val fixedButtons = maxHeight >= 480.dp
        Column {
            LazyColumn(Modifier.weight(1f).padding(horizontal = 24.dp)) {
                item {
                    if (isTwoStep) {
                        Column(
                            Modifier.fillMaxWidth().padding(top = 24.dp, bottom = 16.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Box(
                                Modifier.size(64.dp).clip(CircleShape).background(colors.primary),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Symbols.lock, contentDescription = null, Modifier.size(30.dp), tint = Color.White)
                            }
                            Text(
                                "Xác minh 2 bước (1/2)",
                                color = colors.primary,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                            Text(
                                "Chọn phương thức nhận mã",
                                Modifier.semantics { heading() },
                                fontSize = 22.sp,
                                lineHeight = 28.sp,
                                fontWeight = FontWeight.Bold,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                "Chọn nơi Zalo sẽ gửi mã xác minh 6 số cho tài khoản của bạn.",
                                color = colors.onSurfaceVariant,
                                fontSize = 14.sp,
                                textAlign = TextAlign.Center,
                            )
                        }
                    } else {
                        Column(
                            Modifier.padding(top = 24.dp, bottom = 12.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(stringResource(R.string.security_question), color = colors.primary)
                            Text(
                                question.title,
                                Modifier.semantics { heading() },
                                fontSize = 22.sp,
                                lineHeight = 28.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                            if (question.message.isNotEmpty()) {
                                Text(question.message, color = colors.onSurfaceVariant)
                            }
                        }
                    }
                }
                itemsIndexed(question.choices) { index, choice ->
                    ChoiceRow(choice, state.signIn.avatars[choice.avatarUrl], selected[index], question.required == 1, !state.busy) {
                        state.core.toggleChoice(index)
                    }
                }
                item {
                    Text(
                        stringResource(R.string.password_in_memory),
                        Modifier.padding(vertical = 12.dp),
                        color = colors.onSurfaceVariant,
                        fontSize = 13.sp,
                    )
                    if (!fixedButtons) AnswerButtons(state, question, isTwoStep)
                }
            }
            if (fixedButtons) {
                Column(Modifier.background(colors.surfaceContainer).padding(horizontal = 24.dp)) {
                    AnswerButtons(state, question, isTwoStep)
                }
            }
        }
    }
}

@Composable
private fun AnswerButtons(state: AppState, question: Event.AskQuestion, isTwoStep: Boolean = false) {
    val count = state.signIn.selected.count { it }
    Column(
        Modifier.bottomPadding().padding(vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        SignInStatus(state)
        WideButton(
            when {
                state.busy -> stringResource(R.string.checking)
                isTwoStep -> "Gửi mã xác minh"
                question.required > 0 -> stringResource(R.string.submit_answer_of, count, question.required)
                else -> stringResource(R.string.submit_answer, count)
            },
            { state.core.answerQuestion(normalizePhone(state.signIn.phone), state.signIn.password) },
            primary = true,
            enabled = !state.busy && count >= maxOf(1, question.required),
        )
        WideButton(stringResource(R.string.start_over), state.core::cancelSignIn, enabled = !state.busy)
    }
}

@Composable
private fun ChoiceRow(
    choice: Choice,
    picture: ImageBitmap?,
    selected: Boolean,
    single: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val choose = if (single) {
        Modifier.selectable(selected, enabled, Role.RadioButton, onClick = onClick)
    } else {
        Modifier.toggleable(selected, enabled, Role.Checkbox) { onClick() }
    }
    Surface(
        Modifier.fillMaxWidth().padding(vertical = 4.dp).clip(RoundedCornerShape(14.dp)).then(choose),
        shape = RoundedCornerShape(14.dp),
        color = if (selected) colors.primary.copy(alpha = 0.08f) else colors.surfaceContainer,
        border = BorderStroke(if (selected) 1.5.dp else 1.dp, if (selected) colors.primary else colors.outlineVariant),
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(horizontal = 12.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (single && choice.avatarUrl.isEmpty()) {
                Box(
                    Modifier.size(40.dp).clip(CircleShape).background(colors.primary.copy(alpha = 0.14f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Symbols.lock, contentDescription = null, Modifier.size(20.dp), tint = colors.primary)
                }
            } else {
                Avatar(choice.label, picture = picture)
            }
            Text(choice.label, Modifier.weight(1f), fontSize = 15.sp, lineHeight = 20.sp)
            if (single) RadioButton(selected, null, enabled = enabled) else Checkbox(selected, null, enabled = enabled)
        }
    }
}

@Composable
private fun Code(state: AppState, step: Event.AskCode) {
    val signIn = state.signIn
    val colors = MaterialTheme.colorScheme
    val submit = { state.core.answerCode(normalizePhone(signIn.phone), signIn.password, signIn.code) }
    var canResend by remember(step) { mutableStateOf(false) }
    LaunchedEffect(step) {
        delay(step.waitMinutes.minutes)
        canResend = true
    }
    Page {
        Column(
            Modifier.fillMaxWidth().padding(top = 12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                Modifier.size(64.dp).clip(CircleShape).background(colors.primary),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Symbols.lock, contentDescription = null, Modifier.size(30.dp), tint = Color.White)
            }
            Text(
                stringResource(R.string.code_task),
                Modifier.semantics { heading() },
                fontSize = 22.sp,
                lineHeight = 28.sp,
                fontWeight = FontWeight.Bold,
                textAlign = TextAlign.Center,
            )
            Text(
                step.way,
                color = colors.onSurfaceVariant,
                textAlign = TextAlign.Center,
                fontSize = 14.sp,
            )
        }
        // Native 6-digit Telegram-style OTP boxes (no WebView).
        Box(Modifier.fillMaxWidth().padding(vertical = 8.dp), contentAlignment = Alignment.Center) {
            BasicTextField(
                value = signIn.code,
                onValueChange = { text -> signIn.code = text.filter { it in '0'..'9' }.take(6) },
                enabled = !state.busy,
                singleLine = true,
                cursorBrush = SolidColor(Color.Transparent),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { if (signIn.code.length == 6) submit() }),
                decorationBox = { inner ->
                    Box(contentAlignment = Alignment.Center) {
                        Box(Modifier.alpha(0f)) { inner() }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            repeat(6) { idx ->
                                val char = signIn.code.getOrNull(idx)?.toString().orEmpty()
                                val active = idx == signIn.code.length.coerceAtMost(5)
                                Box(
                                    Modifier
                                        .width(44.dp)
                                        .height(54.dp)
                                        .clip(RoundedCornerShape(12.dp))
                                        .background(colors.surfaceContainer)
                                        .border(
                                            if (active) 2.dp else 1.dp,
                                            if (active) colors.primary else colors.outlineVariant,
                                            RoundedCornerShape(12.dp),
                                        ),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Text(
                                        char,
                                        fontSize = 22.sp,
                                        fontWeight = FontWeight.Bold,
                                        color = colors.onSurface,
                                    )
                                }
                            }
                        }
                    }
                },
            )
        }
        SignInStatus(state)
        WideButton(
            stringResource(if (state.busy) R.string.checking else R.string.submit_code),
            submit,
            primary = true,
            enabled = !state.busy && signIn.code.length == 6,
        )
        WideButton(
            if (canResend) stringResource(R.string.resend_code) else stringResource(R.string.resend_wait, step.waitMinutes),
            { state.core.answerQuestion(normalizePhone(signIn.phone), signIn.password) },
            enabled = !state.busy && canResend,
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
            TextButton(signIn::leaveCode, enabled = !state.busy) { Text(stringResource(R.string.other_way)) }
            TextButton(state.core::cancelSignIn, enabled = !state.busy) { Text(stringResource(R.string.start_over)) }
        }
        Text(
            stringResource(R.string.password_in_memory),
            color = colors.onSurfaceVariant,
            fontSize = 13.sp,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
private fun Captcha(state: AppState, captcha: Pixels) {
    val signIn = state.signIn
    val submit = { state.core.answerCaptcha(normalizePhone(signIn.phone), signIn.password, signIn.captchaAnswer) }
    Page {
        Text(stringResource(R.string.security_check), color = MaterialTheme.colorScheme.primary)
        Text(
            stringResource(R.string.captcha_task),
            Modifier.semantics { heading() },
            fontSize = 22.sp,
            lineHeight = 28.sp,
            fontWeight = FontWeight.SemiBold,
        )
        Image(
            remember(captcha) { captcha.toImage() },
            stringResource(R.string.captcha_image),
            // White, because the characters can be dark on a transparent picture.
            Modifier.fillMaxWidth().height(96.dp).background(Color.White),
        )
        OutlinedTextField(
            value = signIn.captchaAnswer,
            onValueChange = { signIn.captchaAnswer = it },
            modifier = Modifier.fillMaxWidth(),
            enabled = !state.busy,
            label = { Text(stringResource(R.string.captcha_answer)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Ascii,
                imeAction = ImeAction.Go,
            ),
            keyboardActions = KeyboardActions(onGo = { submit() }),
        )
        SignInStatus(state)
        WideButton(
            stringResource(if (state.busy) R.string.checking else R.string.submit_captcha),
            submit,
            primary = true,
            enabled = !state.busy,
        )
        WideButton(stringResource(R.string.start_over), state.core::cancelSignIn, enabled = !state.busy)
        Text(
            stringResource(R.string.password_in_memory),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontSize = 14.sp,
        )
    }
}

/** The core's message, or what this step is about until the core says something. TalkBack reads changes. */
@Composable
private fun SignInStatus(state: AppState) {
    val rejection = state.signIn.question?.rejection
    val hint = when {
        state.signIn.codeStep != null -> ""
        rejection != null -> stringResource(R.string.answer_rejected, rejection)
        state.signIn.question != null -> stringResource(R.string.question_needed)
        state.signIn.captcha != null -> stringResource(R.string.captcha_needed)
        else -> ""
    }
    val spoken = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    val colors = MaterialTheme.colorScheme
    when {
        state.status.isNotEmpty() -> StatusText(state, spoken)
        hint.isNotEmpty() ->
            Text(hint, spoken, color = if (rejection != null) colors.error else colors.onSurfaceVariant)
    }
}

/** A page that scrolls, and stays clear of the keyboard. */
@Composable
private fun Page(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.screenPadding().verticalScroll(rememberScrollState()).bottomPadding().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}

@Composable
private fun Modifier.bottomPadding() = windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
