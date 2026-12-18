package com.tuvima.onyxstudio

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  // Android hides the home network's "who is here" announcements from apps unless they hold this lock.
  // Onyx Studio needs them to find your PC (`_onyxstudio._tcp`). It is held only while the app is open.
  private var multicastLock: WifiManager.MulticastLock? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onResume() {
    super.onResume()
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    if (multicastLock == null) {
      multicastLock = wifi?.createMulticastLock("onyx-studio-mdns")?.apply { setReferenceCounted(false) }
    }
    multicastLock?.acquire()
  }

  override fun onPause() {
    multicastLock?.let { if (it.isHeld) it.release() }
    super.onPause()
  }
}
