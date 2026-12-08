package app.headsetbridge.core

/**
 * What to do when the PC says it started sending its sound. The phone's own switch wins:
 * a start that crosses a fresh "off" on the wire is refused, so the switch never flips back.
 */
enum class PcStreamPolicy {
    Play, Refuse, AcceptFromPc;

    companion object {
        /** A start this soon after the user switched off is a stale reply, not the PC's choice. */
        const val GRACE_MS = 3_000L

        fun onStart(want: Boolean, msSinceToggle: Long): PcStreamPolicy = when {
            want -> Play
            msSinceToggle < GRACE_MS -> Refuse
            else -> AcceptFromPc
        }
    }
}
