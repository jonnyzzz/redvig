package dev.redvig.runtime

import org.junit.runner.RunWith
import org.junit.runners.Suite

@RunWith(Suite::class)
@Suite.SuiteClasses(OutputTest::class, ScreenTest::class)
class RuntimeTests
