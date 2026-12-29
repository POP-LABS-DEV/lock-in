package chrisalexanderpop.lockin.wear

import androidx.health.services.client.PassiveListenerService
import androidx.health.services.client.data.DataPointContainer

class HrPassiveService : PassiveListenerService() {
    override fun onNewDataPointsReceived(dataPoints: DataPointContainer) {
        WearHr.onPassive(this, dataPoints)
    }
}
