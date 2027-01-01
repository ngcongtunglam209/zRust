package app.zrust.unofficial

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** The person asked about last. While `profile` and `error` are both null, the answer is on its way. */
class ProfileState(private val core: Core) {
    private var id: Long? = null

    /** What the screen before called this person. */
    var title by mutableStateOf("")
        private set
    var profile by mutableStateOf<Profile?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    /** The user's own, once it has been loaded. */
    var own by mutableStateOf<Profile?>(null)
        private set

    fun load(id: Long, title: String) {
        clear()
        this.id = id
        this.title = title
        core.loadProfile(id)
    }

    fun retry() {
        id?.let { load(it, title) }
    }

    private fun clear() {
        id = null
        title = ""
        profile = null
        error = null
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.Profile -> {
                if (event.id == OWN_PROFILE) own = event.profile ?: own
                if (event.id == id) {
                    profile = event.profile
                    error = event.error
                }
            }
            is Event.SignedIn -> own = null
            Event.SignedOut -> {
                clear()
                own = null
            }
            else -> {}
        }
    }
}

@Composable
fun ProfileScreen(state: AppState) {
    val profile = state.profile.profile
    val error = state.profile.error
    val tg = LocalTelegram.current
    val colors = MaterialTheme.colorScheme
    Column(Modifier.fillMaxSize().background(colors.surfaceContainer)) {
        // Telegram iOS navigation bar
        Column(Modifier.fillMaxWidth().background(tg.headerBg)) {
            Box(
                Modifier.fillMaxWidth().screenPadding().padding(horizontal = 4.dp, vertical = 4.dp),
            ) {
                CompositionLocalProvider(LocalContentColor provides tg.headerAccent) {
                    BackButton(state::back)
                }
                Text(
                    stringResource(R.string.profile),
                    Modifier.align(Alignment.Center).semantics { heading() },
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        }
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                .padding(horizontal = 16.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Pictures(state, profile)
            Text(
                profile?.name ?: state.profile.title,
                Modifier.semantics { heading() },
                fontSize = 24.sp,
                lineHeight = 30.sp,
                fontWeight = FontWeight.Bold,
                textAlign = TextAlign.Center,
            )
            when {
                error != null -> {
                    Text(
                        error,
                        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                        color = colors.error,
                    )
                    WideButton(stringResource(R.string.load_again), state.profile::retry)
                }
                profile == null -> Text(
                    stringResource(R.string.loading_profile),
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    color = colors.onSurfaceVariant,
                )
                else -> Details(profile)
            }
        }
    }
    state.pictures.photo?.let { PhotoView(it, state.pictures::closePhoto) }
}

/** The photo, on the lower edge of the cover if there is one. */
@Composable
private fun Pictures(state: AppState, profile: Profile?) {
    val coverUrl = profile?.cover.orEmpty()
    Box(contentAlignment = Alignment.BottomCenter) {
        if (coverUrl.isNotEmpty()) {
            Box(
                Modifier
                    .padding(bottom = 48.dp)
                    .fillMaxWidth()
                    .aspectRatio(2f)
                    .clip(RoundedCornerShape(12.dp))
                    .background(MaterialTheme.colorScheme.outlineVariant),
            ) {
                loaded(state.pictures, coverUrl)?.let {
                    Image(it, stringResource(R.string.cover_photo), Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                }
            }
        }
        val avatarUrl = profile?.avatar.orEmpty()
        val photo = loaded(state.pictures, avatarUrl)
        val label = stringResource(R.string.profile_photo)
        Box(
            Modifier
                .border(4.dp, MaterialTheme.colorScheme.surface, CircleShape)
                .padding(4.dp)
                .clip(CircleShape)
                .then(if (photo != null) Modifier.clickable { state.pictures.openPhoto(avatarUrl) } else Modifier)
                .then(if (photo != null) Modifier.semantics { contentDescription = label } else Modifier),
        ) {
            Avatar(profile?.name ?: state.profile.title, picture = photo, size = 96.dp)
        }
    }
}

/** Null if it cannot be loaded, because a profile or a friend is complete without it. Asked for once it has been on screen for `afterMs`. */
@Composable
fun loaded(pictures: PictureState, url: String, afterMs: Long = 0): ImageBitmap? {
    if (url.isEmpty()) return null
    val picture = pictures[url]
    LaunchedEffect(url, picture == null) {
        delay(afterMs)
        pictures.show(url)
    }
    return (picture as? Picture.Loaded)?.image
}

@Composable
private fun Details(profile: Profile) {
    val colors = MaterialTheme.colorScheme
    val quiet = colors.onSurfaceVariant
    val tg = LocalTelegram.current
    if (profile.username.isNotEmpty()) {
        Surface(shape = RoundedCornerShape(16.dp), color = colors.surface) {
            Text(
                "@${profile.username}",
                Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
                color = colors.primary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
            )
        }
    }
    if (profile.official || profile.business) {
        Text(
            stringResource(if (profile.official) R.string.official_account else R.string.business_account),
            color = colors.primary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
        )
    }
    if (profile.bio.isNotEmpty()) {
        Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
            Text(profile.bio, Modifier.padding(14.dp), fontSize = 15.sp, textAlign = TextAlign.Center)
        }
    }
    val rows = listOf(
        R.string.gender to when (profile.gender) {
            "Male" -> stringResource(R.string.male)
            "Female" -> stringResource(R.string.female)
            else -> ""
        },
        R.string.birthday to profile.birthday,
        R.string.phone_number to profile.phone,
    ).filter { (_, value) -> value.isNotEmpty() }
    if (rows.isEmpty()) {
        Text(stringResource(R.string.nothing_shared), color = quiet, textAlign = TextAlign.Center)
    } else {
        // iOS Grouped Inset Card
        Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
            Column {
                rows.forEachIndexed { index, (name, value) ->
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp)
                            .semantics(mergeDescendants = true) {},
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(stringResource(name), color = quiet, fontSize = 13.sp)
                        Text(value, color = colors.onSurface, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                    }
                    if (index < rows.lastIndex) {
                        HorizontalDivider(Modifier.padding(start = 16.dp), thickness = 0.5.dp, color = tg.divider)
                    }
                }
            }
        }
    }
}
