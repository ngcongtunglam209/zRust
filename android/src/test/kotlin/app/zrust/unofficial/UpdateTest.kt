package app.zrust.unofficial

import java.net.URL
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateTest {
    @Test
    fun aHigherVersionIsNewer() {
        assertEquals(16777472, versionCode("0.1.0")) // what the first builds have
        assertTrue(isNewer("0.1.1", "0.1.0"))
        assertTrue(isNewer("0.10.0", "0.9.9"))
        assertTrue(isNewer("1.0.0", "0.255.255"))
        assertFalse(isNewer("0.1.0", "0.1.0"))
        assertFalse(isNewer("0.1.0", "0.2.0"))
        for (bad in listOf("", "1.0", "1.0.0.0", "1.0.0-beta", "0.256.0", "0.-1.0")) assertNull(bad, versionCode(bad))
    }

    private fun answer(tag: String = "v0.2.0", apk: String = "zrust.apk", body: String = "\"New:\\r\\n- Tin\\n\"") = """
        {"tag_name": "$tag", "body": $body, "assets": [
            {"name": "zrust.apk.sha256", "browser_download_url": "https://github.com/a/b/x", "size": 76, "digest": null},
            {"name": "$apk", "browser_download_url": "https://github.com/a/b/y", "size": 4500000, "digest": "sha256:00ff"}]}
    """

    @Test
    fun readsARelease() {
        val release = readRelease(answer())
        assertEquals("0.2.0", release.version)
        assertEquals("New:\r\n- Tin", release.notes)
        assertEquals("https://github.com/a/b/y", release.url)
        assertEquals(4500000, release.size)
        assertEquals("00ff", release.sha256)
        assertEquals("", readRelease(answer(body = "null")).notes)
        for (bad in listOf(answer(tag = "nightly"), answer(apk = "other.apk"), "{}", "<html>")) {
            assertThrows(Exception::class.java) { readRelease(bad) }
        }
    }

    @Test
    fun onlyGitHubIsAsked() {
        assertTrue(isGitHub(URL(LATEST_RELEASE)))
        assertTrue(isGitHub(URL("https://github.com/a/b/releases/download/v1/zrust.apk")))
        assertTrue(isGitHub(URL("https://release-assets.githubusercontent.com/a?b=c")))
        for (bad in listOf(
            "http://github.com/a", "https://github.com:444/a", "https://github.com@example.com/a", "https://a@github.com/a",
            "https://github.com.example.com/a", "https://raw.githubusercontent.com/a", "https://example.com/github.com",
        )) assertFalse(bad, isGitHub(URL(bad)))
    }
}
