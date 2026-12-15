<?php

namespace Tests\Support;

use App\Services\Mqtt\MqttPublisher;
use RuntimeException;

/**
 * Records publishes instead of touching a real broker.
 */
class FakeMqttPublisher implements MqttPublisher
{
    /** @var list<array{topic: string, payload: array<string, mixed>, retain: bool}> */
    public array $published = [];

    public bool $fail = false;

    public function publish(string $topic, array $payload, bool $retain = false): void
    {
        if ($this->fail) {
            throw new RuntimeException('fake broker unreachable');
        }

        $this->published[] = [
            'topic' => $topic,
            'payload' => $payload,
            'retain' => $retain,
        ];
    }
}
