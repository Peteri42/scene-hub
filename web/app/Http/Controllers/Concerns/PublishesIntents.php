<?php

namespace App\Http\Controllers\Concerns;

use App\Services\Mqtt\MqttPublisher;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\Log;

trait PublishesIntents
{
    /**
     * Publish an intent to MQTT; 502 {"error":"mqtt_unreachable"} when the
     * broker cannot be reached (real reason goes to the log).
     */
    protected function publishIntent(MqttPublisher $publisher, string $topic, array $payload): JsonResponse
    {
        try {
            $publisher->publish($topic, $payload);
        } catch (\Throwable $e) {
            Log::warning('MQTT publish failed', [
                'topic' => $topic,
                'payload' => $payload,
                'exception' => $e,
            ]);

            return response()->json(['error' => 'mqtt_unreachable'], 502);
        }

        return response()->json([
            'published' => [
                'topic' => $topic,
                'payload' => $payload,
            ],
        ]);
    }
}
