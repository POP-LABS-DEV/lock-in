package dev.lockin.enforcer

import android.content.Context
import android.content.ContextWrapper
import org.junit.Assert.assertNull
import org.junit.Test

class AppRedirectorTest {
    @Test
    fun blankOrSelfPackageReturnsNullIntent() {
        val dummyContext = object : ContextWrapper(null) {
            override fun getPackageName(): String = "chrisalexanderpop.lockin.app"
            override fun getPackageManager(): android.content.pm.PackageManager? = null
        }
        assertNull(AppRedirector.buildRedirectIntent(dummyContext, ""))
        assertNull(AppRedirector.buildRedirectIntent(dummyContext, "   "))
        assertNull(AppRedirector.buildRedirectIntent(dummyContext, "chrisalexanderpop.lockin.app"))
        assertNull(AppRedirector.buildRedirectIntent(dummyContext, "com.other.app"))
    }
}
