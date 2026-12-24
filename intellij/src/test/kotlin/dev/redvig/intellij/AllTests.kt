package dev.redvig.intellij

import org.junit.runner.RunWith
import org.junit.runners.Suite

@RunWith(Suite::class)
@Suite.SuiteClasses(JsonTest::class, MarkerFileTest::class, HttpApiTest::class, PluginZipTest::class)
class AllTests
