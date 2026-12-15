<?php

use Tests\Support\MqttPublisherTesting;
use Tests\TestCase;

pest()->extend(TestCase::class)
    ->use(MqttPublisherTesting::class)
    ->in('Feature');
