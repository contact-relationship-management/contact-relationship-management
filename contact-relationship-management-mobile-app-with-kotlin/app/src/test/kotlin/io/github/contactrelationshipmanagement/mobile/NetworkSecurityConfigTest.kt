package io.github.contactrelationshipmanagement.mobile

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** Where each build may use cleartext http (MOB-3): the platform enforces these files, not the URL check. */
class NetworkSecurityConfigTest {
    private fun config(sourceSet: String): String = File("src/$sourceSet/res/xml/network_security_config.xml").readText()

    private fun cleartextHosts(sourceSet: String): Set<String> =
        config(sourceSet).split("<domain-config ").drop(1)
            .filter { it.startsWith("cleartextTrafficPermitted=\"true\"") }
            .flatMap { block -> Regex("<domain [^>]*>([^<]+)</domain>").findAll(block.substringBefore("</domain-config>")).map { it.groupValues[1] } }
            .toSet()

    @Test fun aReleaseBuildAllowsOnlyThePhoneItself() =
        assertEquals(setOf("localhost", "127.0.0.1", "::1"), cleartextHosts("main"))

    /** On a network, 10.0.2.2 is another computer; only on the emulator is it the one running it. */
    @Test fun aDebugBuildAddsOnlyTheEmulatorsHost() =
        assertEquals(cleartextHosts("main") + "10.0.2.2", cleartextHosts("debug"))

    @Test fun everythingElseIsRefusedInBoth() {
        for (sourceSet in listOf("main", "debug")) {
            assertTrue("<base-config cleartextTrafficPermitted=\"false\" />" in config(sourceSet), sourceSet)
        }
    }
}
