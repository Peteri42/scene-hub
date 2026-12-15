<?php

namespace Tests\Support;

use App\Services\Mqtt\MqttPublisher;

/**
 * Mixin for feature tests: swap the real publisher for the recorder.
 */
trait MqttPublisherTesting
{
    protected function fakePublisher(): FakeMqttPublisher
    {
        $fake = new FakeMqttPublisher;

        $this->app->instance(MqttPublisher::class, $fake);

        return $fake;
    }
}
