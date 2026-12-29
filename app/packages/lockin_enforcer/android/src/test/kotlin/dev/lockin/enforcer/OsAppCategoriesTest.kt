package dev.lockin.enforcer

import android.content.pm.ApplicationInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OsAppCategoriesTest {
    @Test
    fun smsAndChatStayOutOfSocial() {
        val social = ApplicationInfo.CATEGORY_SOCIAL
        assertNull(OsAppCategories.categoryFor("com.google.android.apps.messaging", social, null))
        assertNull(
            OsAppCategories.categoryFor(
                "com.example.sms",
                social,
                "com.example.sms",
            ),
        )
        assertNull(OsAppCategories.categoryFor("com.google.android.contacts", social, null))
        assertNull(OsAppCategories.categoryFor("com.google.android.dialer", social, null))
        assertEquals(
            "communication",
            OsAppCategories.categoryFor("com.discord", social, null),
        )
        assertEquals(
            "communication",
            OsAppCategories.categoryFor("com.whatsapp", social, null),
        )
        assertEquals(
            "social",
            OsAppCategories.categoryFor("com.instagram.android", social, null),
        )
    }
}
