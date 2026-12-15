<?php

namespace App\Services\Mqtt;

/**
 * Publishes play/stop intents to the MQTT broker (see docs/ARCHITECTURE.md).
 *
 * Implementations must fail fast when the broker is unreachable and throw,
 * so HTTP endpoints can translate failures into 502 responses.
 */
interface MqttPublisher
{
    /**
     * @param  array<string, mixed>  $payload  JSON-encoded before sending
     *
     * @throws \Throwable when the broker cannot be reached or the publish fails
     */
    public function publish(string $topic, array $payload, bool $retain = false): void;
}
