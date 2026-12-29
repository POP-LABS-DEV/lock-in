package dev.lockin.v2.harness

@Target(AnnotationTarget.CLASS)
@Retention(AnnotationRetention.RUNTIME)
annotation class Scenario(
    val id: String,
    val vectors: Array<String>,
    val tags: Array<String>,
    val last: Boolean = false,
)
