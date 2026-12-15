<?php

namespace App\Services\Mqtt;

use PhpMqtt\Client\ConnectionSettings;
use PhpMqtt\Client\MqttClient;

/**
 * Real publisher backed by php-mqtt/client (pure PHP). One short-lived
 * connection per publish — the API only publishes a couple of intents,
 * so keeping a persistent connection is not worth the complexity.
 */
class PhpMqttPublisher implements MqttPublisher
{
    /**
     * php-mqtt/client takes whole-second timeouts; 1s connect + 2s socket
     * keeps endpoints responsive when the broker is down (~1.5s fail-fast).
     */
    private const CONNECT_TIMEOUT_SECONDS = 1;

    private const SOCKET_TIMEOUT_SECONDS = 2;

    public function __construct(
        private readonly string $host = '127.0.0.1',
        private readonly int $port = 1883,
    ) {}

    public function publish(string $topic, array $payload, bool $retain = false): void
    {
        $settings = (new ConnectionSettings)
            ->setConnectTimeout(self::CONNECT_TIMEOUT_SECONDS)
            ->setSocketTimeout(self::SOCKET_TIMEOUT_SECONDS);

        $client = new MqttClient($this->host, $this->port, 'scenehub-api');

        $client->connect($settings, true);

        try {
            $client->publish(
                $topic,
                json_encode($payload, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES),
                1,
                $retain,
            );
        } finally {
            $client->disconnect();
        }
    }
}
