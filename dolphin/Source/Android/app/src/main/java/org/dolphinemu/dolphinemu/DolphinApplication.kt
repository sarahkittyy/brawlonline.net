// SPDX-License-Identifier: GPL-2.0-or-later

package org.dolphinemu.dolphinemu

import android.app.Activity
import android.app.Application
import android.content.Context
import android.hardware.usb.UsbManager
import org.dolphinemu.dolphinemu.utils.ActivityTracker
import org.dolphinemu.dolphinemu.utils.DirectoryInitialization
import org.dolphinemu.dolphinemu.utils.GCAdapter
import org.dolphinemu.dolphinemu.utils.WiimoteAdapter

/**
 * Open (Brawl Online) for an app that embeds Dolphin: it can keep Dolphin out of its own processes
 * ([startsDolphin]) and give Dolphin its user folder ([DirectoryInitialization.userDirectoryOverride]).
 */
open class DolphinApplication : Application() {
    private val activityTracker = ActivityTracker()

    /** Whether this process runs Dolphin (Dolphin's own app: always). */
    protected open fun startsDolphin(): Boolean = true

    override fun onCreate() {
        super.onCreate()
        instance = this
        if (!startsDolphin()) {
            return
        }
        registerActivityLifecycleCallbacks(activityTracker)
        System.loadLibrary(BuildConfig.NATIVE_LIBRARY)

        val usbManager = getSystemService(USB_SERVICE) as UsbManager
        GCAdapter.manager = usbManager
        WiimoteAdapter.manager = usbManager

        if (DirectoryInitialization.shouldStart(applicationContext)) {
            DirectoryInitialization.start(applicationContext)
        }
    }

    companion object {
        @JvmStatic
        lateinit var instance: DolphinApplication
            private set

        @JvmStatic
        fun getAppContext(): Context = instance.applicationContext

        @JvmStatic
        fun getAppActivity(): Activity? = instance.activityTracker.currentActivity
    }
}
