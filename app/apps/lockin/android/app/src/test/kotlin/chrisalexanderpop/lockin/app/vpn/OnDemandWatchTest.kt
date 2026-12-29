package chrisalexanderpop.lockin.app.vpn

import android.net.Network
import android.net.NetworkCapabilities
import dev.lockin.proto.network.v1.OnDemandAction
import dev.lockin.proto.network.v1.OnDemandTransport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.io.File
import java.lang.reflect.Proxy
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.nio.file.Path
import java.util.jar.Attributes
import java.util.jar.JarEntry
import java.util.jar.JarOutputStream
import java.util.jar.Manifest

class OnDemandWatchTest {
    @Test
    fun factsKeepWifiSsidMeteredAndScreen() {
        val facts = factsOf(
            OnDemandReading(
                wifi = true,
                cell = false,
                metered = true,
                ssid = cleanSsid("\"home\""),
                screenOn = true,
            ),
        )
        assertEquals(OnDemandTransport.ON_DEMAND_TRANSPORT_WIFI, facts.transport)
        assertEquals("home", facts.ssid)
        assertTrue(facts.metered)
        assertTrue(facts.screenOn)
        assertEquals("", cleanSsid("<unknown ssid>"))

        val cell = factsOf(
            OnDemandReading(
                wifi = false,
                cell = true,
                metered = false,
                ssid = "",
                screenOn = false,
            ),
        )
        assertEquals(OnDemandTransport.ON_DEMAND_TRANSPORT_CELL, cell.transport)
        assertFalse(cell.metered)
        assertFalse(cell.screenOn)
    }

    @Test
    fun anotherVpnKeepsTheSlotUnlessForceIsOn() {
        assertTrue(yieldsToOtherVpn(otherVpn = true, forceSlot = false))
        assertFalse(yieldsToOtherVpn(otherVpn = true, forceSlot = true))
        assertFalse(yieldsToOtherVpn(otherVpn = false, forceSlot = false))
    }

    @Test
    fun connectRecordsADemandFactAndPrepareOrNoUpstreamSuppressesIt() {
        val starter = FakeStarter()
        act(OnDemandAction.ON_DEMAND_ACTION_CONNECT, starter)
        assertEquals(listOf("demand"), starter.events)
        assertFalse(starter.events.contains("start"))

        val pending = FakeStarter(consentPending = true)
        act(OnDemandAction.ON_DEMAND_ACTION_CONNECT, pending)
        assertTrue(pending.events.isEmpty())

        val idle = FakeStarter(upstreamPicked = false)
        act(OnDemandAction.ON_DEMAND_ACTION_CONNECT, idle)
        assertTrue(idle.events.isEmpty())
    }

    @Test
    fun vpnStaleAndNonPhysicalLinksDoNotDemand() {
        val vpnWatch = DemandWatch()
        val before = CapabilityBench.reads()
        val vpn = capabilities(internet = true, vpn = true, wifi = true)
        vpnWatch.changed(vpn, vpn)
        vpnWatch.lost()
        assertTrue(vpnWatch.starter.events.isEmpty())
        assertEquals(1, vpnWatch.refreshes)
        assertTrue(CapabilityBench.reads() > before)

        val wifi = capabilities(internet = true, wifi = true)
        val stale = DemandWatch()
        stale.changed(wifi, null)
        assertTrue(stale.starter.events.isEmpty())

        val mismatch = DemandWatch()
        mismatch.changed(wifi, capabilities(wifi = true))
        assertTrue(mismatch.starter.events.isEmpty())

        val bare = DemandWatch()
        val bluetooth = capabilities(internet = true, bluetooth = true)
        bare.changed(bluetooth, bluetooth)
        assertTrue(bare.starter.events.isEmpty())
    }

    @Test
    fun aPhysicalInternetLinkStillDemands() {
        val wireless = DemandWatch()
        val wifi = capabilities(internet = true, wifi = true)
        wireless.changed(wifi, wifi)
        wireless.lost()
        assertEquals(listOf("demand"), wireless.starter.events)
        assertEquals(1, wireless.refreshes)

        val wired = DemandWatch()
        val ethernet = capabilities(internet = true, ethernet = true)
        wired.changed(ethernet, ethernet)
        assertEquals(listOf("demand"), wired.starter.events)

        val cellular = DemandWatch()
        val cell = capabilities(internet = true, cell = true)
        cellular.changed(cell, cell)
        assertEquals(listOf("demand"), cellular.starter.events)
    }

    @Test
    fun leaveRecordsAStopUnlessVpnIsRequired() {
        val starter = FakeStarter()
        act(OnDemandAction.ON_DEMAND_ACTION_LEAVE, starter)
        assertEquals(listOf("stop"), starter.events)

        val held = FakeStarter(requireVpn = true)
        act(OnDemandAction.ON_DEMAND_ACTION_LEAVE, held)
        assertTrue(held.events.isEmpty())
    }
}

private class FakeStarter(
    private val upstreamPicked: Boolean = true,
    private val consentPending: Boolean = false,
    private val requireVpn: Boolean = false,
) : OnDemandStarter {
    val events = mutableListOf<String>()

    override fun upstreamPicked(): Boolean = upstreamPicked

    override fun consentPending(): Boolean = consentPending

    override fun requireVpn(): Boolean = requireVpn

    override fun start() {
        events += "start"
    }

    override fun stop() {
        events += "stop"
    }

    override fun noteDemand() {
        events += "demand"
    }
}

private fun capabilities(
    internet: Boolean = false,
    vpn: Boolean = false,
    wifi: Boolean = false,
    cell: Boolean = false,
    ethernet: Boolean = false,
    bluetooth: Boolean = false,
): NetworkCapabilities = CapabilityBench.capabilities(
    internet = internet,
    vpn = vpn,
    wifi = wifi,
    cell = cell,
    ethernet = ethernet,
    bluetooth = bluetooth,
)

private class DemandWatch {
    val starter = FakeStarter()
    var refreshes = 0
    private var live: NetworkCapabilities? = null
    private val callback = OnDemandCallback(
        context = null,
        starter = starter,
        liveCapabilities = { live },
        action = OnDemandAction.ON_DEMAND_ACTION_CONNECT,
        refresh = { refreshes += 1 },
    )

    fun changed(reported: NetworkCapabilities, current: NetworkCapabilities?) {
        live = current
        callback.onCapabilitiesChanged(CapabilityBench.network(), reported)
    }

    fun lost() {
        callback.onLost(CapabilityBench.network())
    }
}

/**
 * The SDK unit-test jar throws from NetworkCapabilities. This keeps that class and makes
 * hasTransport and hasCapability report the transports the test bound to each instance.
 */
private object CapabilityBench {
    @Volatile
    private var ready = false
    private lateinit var agent: Class<*>

    fun reads(): Int {
        install()
        return agent.getField("reads").getInt(null)
    }

    fun network(): Network {
        install()
        val ctor = Network::class.java.getDeclaredConstructor()
        ctor.isAccessible = true
        return ctor.newInstance()
    }

    fun capabilities(
        internet: Boolean,
        vpn: Boolean,
        wifi: Boolean,
        cell: Boolean,
        ethernet: Boolean,
        bluetooth: Boolean,
    ): NetworkCapabilities {
        install()
        val ctor = NetworkCapabilities::class.java.getDeclaredConstructor()
        ctor.isAccessible = true
        val caps = ctor.newInstance()
        var transports = 0L
        if (vpn) transports = transports or (1L shl NetworkCapabilities.TRANSPORT_VPN)
        if (wifi) transports = transports or (1L shl NetworkCapabilities.TRANSPORT_WIFI)
        if (cell) transports = transports or (1L shl NetworkCapabilities.TRANSPORT_CELLULAR)
        if (ethernet) transports = transports or (1L shl NetworkCapabilities.TRANSPORT_ETHERNET)
        if (bluetooth) transports = transports or (1L shl NetworkCapabilities.TRANSPORT_BLUETOOTH)
        var held = 0L
        if (internet) held = held or (1L shl NetworkCapabilities.NET_CAPABILITY_INTERNET)
        agent.getMethod("bind", Any::class.java, Long::class.javaPrimitiveType, Long::class.javaPrimitiveType)
            .invoke(null, caps, transports, held)
        return caps
    }

    private fun install() {
        if (ready) return
        synchronized(this) {
            if (ready) return
            val dir = Files.createTempDirectory("lockin-caps")
            Files.write(dir.resolve("CapsAgent.java"), CAPS_AGENT.trim().toByteArray())
            Files.write(dir.resolve("Attacher.java"), ATTACHER.trim().toByteArray())
            val javac = Path.of(System.getProperty("java.home"), "bin", "javac")
            val javaBin = Path.of(System.getProperty("java.home"), "bin", "java")
            exec(
                javac.toString(),
                "-d",
                dir.toString(),
                dir.resolve("CapsAgent.java").toString(),
                dir.resolve("Attacher.java").toString(),
            )
            val jar = dir.resolve("agent.jar")
            val manifest = Manifest()
            manifest.mainAttributes[Attributes.Name.MANIFEST_VERSION] = "1.0"
            manifest.mainAttributes.putValue("Agent-Class", "CapsAgent")
            manifest.mainAttributes.putValue("Can-Retransform-Classes", "true")
            manifest.mainAttributes.putValue("Can-Redefine-Classes", "true")
            JarOutputStream(Files.newOutputStream(jar), manifest).use { out ->
                out.putNextEntry(JarEntry("CapsAgent.class"))
                out.write(Files.readAllBytes(dir.resolve("CapsAgent.class")))
                out.closeEntry()
            }
            val java = if (Files.isExecutable(javaBin)) javaBin.toString() else "java"
            val pid = File("/proc/self").canonicalFile.name
            exec(java, "-cp", dir.toString(), "Attacher", pid, jar.toString())
            agent = ClassLoader.getSystemClassLoader().loadClass("CapsAgent")
            val instrumentation = agent.getField("inst").get(null)
            val transformerType = Class.forName("java.lang.instrument.ClassFileTransformer")
            var patchError: Throwable? = null
            val transformer = Proxy.newProxyInstance(
                transformerType.classLoader,
                arrayOf(transformerType),
            ) { _, method, args ->
                if (method.name != "transform") {
                    return@newProxyInstance when (method.name) {
                        "hashCode" -> System.identityHashCode(transformerType)
                        "equals" -> false
                        "toString" -> "caps"
                        else -> null
                    }
                }
                try {
                    val name = args?.firstOrNull { it is String } as String?
                    val bytes = args?.lastOrNull() as? ByteArray ?: return@newProxyInstance null
                    when (name) {
                        "android/net/NetworkCapabilities" -> patchCapabilities(bytes)
                        "android/net/Network" -> patchNetwork(bytes)
                        else -> null
                    }
                } catch (error: Throwable) {
                    patchError = error
                    null
                }
            }
            val instrumentType = Class.forName("java.lang.instrument.Instrumentation")
            val addTransformer = instrumentType.getMethod(
                "addTransformer",
                transformerType,
                Boolean::class.javaPrimitiveType,
            )
            addTransformer.invoke(instrumentation, transformer, true)
            val capsClass = NetworkCapabilities::class.java
            val networkClass = Network::class.java
            val modifiable = instrumentType.getMethod("isModifiableClass", Class::class.java)
            val capsModifiable = modifiable.invoke(instrumentation, capsClass) as Boolean
            val networkModifiable = modifiable.invoke(instrumentation, networkClass) as Boolean
            if (!capsModifiable || !networkModifiable) {
                error("NetworkCapabilities is not modifiable in this unit-test JVM")
            }
            val retransform = instrumentType.getMethod("retransformClasses", Class.forName("[Ljava.lang.Class;"))
            retransform.invoke(instrumentation, arrayOf<Class<*>>(capsClass, networkClass))
            patchError?.let { throw it }
            ready = true
        }
    }
}

private fun exec(vararg command: String) {
    val process = ProcessBuilder(*command).redirectErrorStream(true).start()
    val output = process.inputStream.readBytes().decodeToString()
    val code = process.waitFor()
    if (code != 0) error("${command.first()} failed ($code): $output")
}

private fun patchCapabilities(bytes: ByteArray): ByteArray {
    val patcher = ClassPatcher(bytes)
    val objectInit = patcher.findMethodRef("java/lang/Object", "<init>", "()V")
    val transport = patcher.addMethodRef("CapsAgent", "transport", "(Ljava/lang/Object;I)Z")
    val capability = patcher.addMethodRef("CapsAgent", "capability", "(Ljava/lang/Object;I)Z")
    patcher.replaceCode("<init>", "()V", initBody(objectInit), 1, 1)
    patcher.replaceCode("<init>", "(Landroid/net/NetworkCapabilities;)V", initBody(objectInit), 1, 2)
    patcher.replaceCode("hasTransport", "(I)Z", queryBody(transport), 2, 2)
    patcher.replaceCode("hasCapability", "(I)Z", queryBody(capability), 2, 2)
    return patcher.finish()
}

private fun patchNetwork(bytes: ByteArray): ByteArray {
    val patcher = ClassPatcher(bytes)
    val objectInit = patcher.findMethodRef("java/lang/Object", "<init>", "()V")
    patcher.replaceCode("<init>", "()V", initBody(objectInit), 1, 1)
    return patcher.finish()
}

private fun initBody(objectInit: Int): ByteArray = byteArrayOf(
    0x2A,
    0xB7.toByte(),
    (objectInit shr 8).toByte(),
    objectInit.toByte(),
    0xB1.toByte(),
)

private fun queryBody(methodRef: Int): ByteArray = byteArrayOf(
    0x2A,
    0x1B,
    0xB8.toByte(),
    (methodRef shr 8).toByte(),
    methodRef.toByte(),
    0xAC.toByte(),
)

private class ClassPatcher(original: ByteArray) {
    private val minor: Int
    private val major: Int
    private val cpCount: Int
    private val cp: Array<ByteArray?>
    private val extra = mutableListOf<ByteArray>()
    private val betweenCpAndMethods: ByteArray
    private val methods = mutableListOf<Method>()
    private val tail: ByteArray

    private class Method(
        val access: Int,
        val name: Int,
        val desc: Int,
        val nameText: String,
        val descText: String,
        val attributes: ByteArray,
    ) {
        var code: ByteArray? = null
        var maxStack = 0
        var maxLocals = 0
        var replaced = false
    }

    init {
        val input = ByteBuffer.wrap(original)
        if (input.int != 0xCAFEBABE.toInt()) error("class magic")
        minor = input.short.toInt() and 0xFFFF
        major = input.short.toInt() and 0xFFFF
        cpCount = input.short.toInt() and 0xFFFF
        cp = arrayOfNulls(cpCount)
        var index = 1
        while (index < cpCount) {
            val start = input.position()
            val tag = input.get().toInt() and 0xFF
            val slot = index
            when (tag) {
                1 -> {
                    val len = input.short.toInt() and 0xFFFF
                    input.position(input.position() + len)
                }
                7, 8, 16, 19, 20 -> input.position(input.position() + 2)
                15 -> input.position(input.position() + 3)
                3, 4, 9, 10, 11, 12, 17, 18 -> input.position(input.position() + 4)
                5, 6 -> {
                    input.position(input.position() + 8)
                    index++
                }
                else -> error("constant pool tag $tag at $index")
            }
            cp[slot] = original.copyOfRange(start, input.position())
            index++
        }
        val afterCp = input.position()
        skipHeaderAfterPool(input)
        betweenCpAndMethods = original.copyOfRange(afterCp, input.position())
        val methodCount = input.short.toInt() and 0xFFFF
        repeat(methodCount) {
            val access = input.short.toInt() and 0xFFFF
            val name = input.short.toInt() and 0xFFFF
            val desc = input.short.toInt() and 0xFFFF
            val attrStart = input.position()
            val attrCount = input.short.toInt() and 0xFFFF
            repeat(attrCount) { skipAttribute(input) }
            methods += Method(access, name, desc, utf(name), utf(desc), original.copyOfRange(attrStart, input.position()))
        }
        tail = original.copyOfRange(input.position(), original.size)
    }

    fun findMethodRef(owner: String, name: String, desc: String): Int {
        for (index in 1 until cpCount) {
            val entry = cp[index] ?: continue
            if ((entry[0].toInt() and 0xFF) != 10) continue
            val cls = u2(entry, 1)
            val nat = u2(entry, 3)
            if (className(cls) == owner && natName(nat) == name && natDesc(nat) == desc) return index
        }
        error("missing $owner.$name$desc")
    }

    fun addMethodRef(owner: String, name: String, desc: String): Int {
        val cls = addClass(owner)
        val nat = addNameAndType(name, desc)
        return add(byteArrayOf(10, (cls shr 8).toByte(), cls.toByte(), (nat shr 8).toByte(), nat.toByte()))
    }

    fun replaceCode(name: String, desc: String, code: ByteArray, maxStack: Int, maxLocals: Int) {
        val method = methods.firstOrNull { it.nameText == name && it.descText == desc }
            ?: error("no method $name$desc")
        method.replaced = true
        method.code = code
        method.maxStack = maxStack
        method.maxLocals = maxLocals
    }

    fun finish(): ByteArray {
        var codeName = -1
        for (index in 1 until cpCount) {
            val entry = cp[index] ?: continue
            if ((entry[0].toInt() and 0xFF) == 1 && utf(index) == "Code") codeName = index
        }
        if (codeName < 0) error("no Code attribute")
        val raw = ByteArrayOutputStream()
        val out = DataOutputStream(raw)
        out.writeInt(0xCAFEBABE.toInt())
        out.writeShort(minor)
        out.writeShort(major)
        out.writeShort(cpCount + extra.size)
        for (index in 1 until cpCount) {
            cp[index]?.let { out.write(it) }
        }
        for (entry in extra) out.write(entry)
        out.write(betweenCpAndMethods)
        out.writeShort(methods.size)
        for (method in methods) {
            out.writeShort(method.access)
            out.writeShort(method.name)
            out.writeShort(method.desc)
            val code = method.code
            if (!method.replaced || code == null) {
                out.write(method.attributes)
                continue
            }
            out.writeShort(1)
            out.writeShort(codeName)
            out.writeInt(2 + 2 + 4 + code.size + 2 + 2)
            out.writeShort(method.maxStack)
            out.writeShort(method.maxLocals)
            out.writeInt(code.size)
            out.write(code)
            out.writeShort(0)
            out.writeShort(0)
        }
        out.write(tail)
        out.flush()
        return raw.toByteArray()
    }

    private fun addClass(name: String): Int {
        val utf = addUtf(name)
        return add(byteArrayOf(7, (utf shr 8).toByte(), utf.toByte()))
    }

    private fun addNameAndType(name: String, desc: String): Int {
        val nameIndex = addUtf(name)
        val descIndex = addUtf(desc)
        return add(
            byteArrayOf(
                12,
                (nameIndex shr 8).toByte(),
                nameIndex.toByte(),
                (descIndex shr 8).toByte(),
                descIndex.toByte(),
            ),
        )
    }

    private fun addUtf(text: String): Int {
        val raw = text.toByteArray(StandardCharsets.UTF_8)
        val entry = ByteArray(3 + raw.size)
        entry[0] = 1
        entry[1] = (raw.size shr 8).toByte()
        entry[2] = raw.size.toByte()
        raw.copyInto(entry, 3)
        return add(entry)
    }

    private fun add(entry: ByteArray): Int {
        extra += entry
        return cpCount + extra.size - 1
    }

    private fun utf(index: Int): String {
        val entry = cp[index] ?: error("empty constant $index")
        if ((entry[0].toInt() and 0xFF) != 1) error("not utf $index")
        val len = u2(entry, 1)
        return String(entry, 3, len, StandardCharsets.UTF_8)
    }

    private fun className(index: Int): String = utf(u2(cp[index]!!, 1))

    private fun natName(index: Int): String = utf(u2(cp[index]!!, 1))

    private fun natDesc(index: Int): String = utf(u2(cp[index]!!, 3))

    private fun u2(entry: ByteArray, offset: Int): Int =
        ((entry[offset].toInt() and 0xFF) shl 8) or (entry[offset + 1].toInt() and 0xFF)
}

private fun skipHeaderAfterPool(input: ByteBuffer) {
    input.short
    input.short
    input.short
    val interfaces = input.short.toInt() and 0xFFFF
    input.position(input.position() + interfaces * 2)
    val fields = input.short.toInt() and 0xFFFF
    repeat(fields) { skipMember(input) }
}

private fun skipMember(input: ByteBuffer) {
    input.short
    input.short
    input.short
    val attributes = input.short.toInt() and 0xFFFF
    repeat(attributes) { skipAttribute(input) }
}

private fun skipAttribute(input: ByteBuffer) {
    input.short
    val len = input.int
    input.position(input.position() + len)
}

private const val CAPS_AGENT = """
import java.lang.instrument.Instrumentation;
import java.util.IdentityHashMap;
import java.util.Map;

public class CapsAgent {
    public static volatile Instrumentation inst;
    public static int reads;
    private static final Map<Object, long[]> BITS = new IdentityHashMap<>();

    public static void agentmain(String args, Instrumentation instrumentation) {
        inst = instrumentation;
    }

    public static void bind(Object caps, long transports, long capabilities) {
        BITS.put(caps, new long[] {transports, capabilities});
    }

    public static boolean transport(Object caps, int transport) {
        reads++;
        long[] bits = BITS.get(caps);
        if (bits == null) return false;
        return (bits[0] & (1L << transport)) != 0;
    }

    public static boolean capability(Object caps, int capability) {
        reads++;
        long[] bits = BITS.get(caps);
        if (bits == null) return false;
        return (bits[1] & (1L << capability)) != 0;
    }
}
"""

private const val ATTACHER = """
import com.sun.tools.attach.VirtualMachine;

public class Attacher {
    public static void main(String[] args) throws Exception {
        VirtualMachine vm = VirtualMachine.attach(args[0]);
        try {
            vm.loadAgent(args[1]);
        } finally {
            vm.detach();
        }
    }
}
"""
