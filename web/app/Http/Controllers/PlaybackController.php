<?php

namespace App\Http\Controllers;

use App\Http\Controllers\Concerns\PublishesIntents;
use App\Services\Mqtt\MqttPublisher;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class PlaybackController extends Controller
{
    use PublishesIntents;

    public function __construct(private readonly MqttPublisher $publisher) {}

    /**
     * Publish a stop intent on scenehub/stop. Body: {"target":"all"}.
     */
    public function stop(Request $request): JsonResponse
    {
        $validated = $request->validate([
            'target' => ['required', 'in:all'],
        ]);

        return $this->publishIntent($this->publisher, 'scenehub/stop', [
            'target' => $validated['target'],
        ]);
    }
}
