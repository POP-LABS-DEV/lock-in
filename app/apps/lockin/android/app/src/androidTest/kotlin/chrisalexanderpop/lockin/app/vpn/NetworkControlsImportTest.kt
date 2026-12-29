package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class NetworkControlsImportTest {

    private val context: Context = ApplicationProvider.getApplicationContext()

    @Test
    fun importSingleConf() {
        val bytes = readAsset("test_configs/valid.conf")
        val files = listOf(WgFile("valid.conf", bytes))
        val ids = NetworkControls.importFiles(context, files, ByteArray(0))
        assert(ids.size == 1)
        assert(ids[0].startsWith("wg-"))
    }

    @Test
    fun importMultipleConfs() {
        val bytes1 = readAsset("test_configs/valid.conf")
        val bytes2 = readAsset("test_configs/valid2.conf")
        val files = listOf(
            WgFile("valid.conf", bytes1),
            WgFile("valid2.conf", bytes2),
        )
        val ids = NetworkControls.importFiles(context, files, ByteArray(0))
        assert(ids.size == 2)
    }

    @Test
    fun importZipWithTwoConfs() {
        val bytes = readAsset("test_configs/provider.zip")
        val files = listOf(WgFile("provider.zip", bytes))
        val ids = NetworkControls.importFiles(context, files, ByteArray(0))
        assert(ids.size == 2)
    }

    @Test(expected = Exception::class)
    fun importZipWithPostUpIsRejected() {
        val bytes = readAsset("test_configs/bad_postup.zip")
        val files = listOf(WgFile("bad_postup.zip", bytes))
        NetworkControls.importFiles(context, files, ByteArray(0))
    }

    @Test(expected = Exception::class)
    fun importNonWgQuickIsRejected() {
        val bytes = readAsset("test_configs/not_a_zip.conf")
        val files = listOf(WgFile("not_a_zip.conf", bytes))
        NetworkControls.importFiles(context, files, ByteArray(0))
    }

    @Test(expected = Exception::class)
    fun importEmptyListIsRejected() {
        NetworkControls.importFiles(context, emptyList(), ByteArray(0))
    }

    private fun readAsset(path: String): ByteArray {
        val inputStream = context.assets.open(path)
        return inputStream.readBytes()
    }
}