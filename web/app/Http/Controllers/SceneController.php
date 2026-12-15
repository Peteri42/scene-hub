<?php

namespace App\Http\Controllers;

use App\Http\Controllers\Concerns\PublishesIntents;
use App\Http\Requests\SceneRequest;
use App\Models\Scene;
use App\Services\Mqtt\MqttPublisher;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Http\Response;

class SceneController extends Controller
{
    use PublishesIntents;

    public function __construct(private readonly MqttPublisher $publisher) {}

    public function index(): JsonResponse
    {
        return response()->json(
            Scene::orderBy('id')->get()->map(fn (Scene $scene) => $this->transform($scene)),
        );
    }

    public function store(SceneRequest $request): JsonResponse
    {
        $data = $request->validated();

        $scene = Scene::create([
            'name' => $data['name'],
            'slug' => Scene::uniqueSlugFromName($data['name']),
            'description' => $data['description'] ?? null,
            'steps' => $data['steps'],
        ]);

        return response()->json($this->transform($scene), 201);
    }

    public function show(string $slug): JsonResponse
    {
        return response()->json($this->transform($this->findBySlug($slug)));
    }

    /**
     * Full update of name/description/steps. The slug is immutable so callers
     * (engine cache, GUI bookmarks) keep a stable identifier.
     */
    public function update(SceneRequest $request, string $slug): JsonResponse
    {
        $scene = $this->findBySlug($slug);
        $data = $request->validated();

        $scene->update([
            'name' => $data['name'],
            'description' => $data['description'] ?? null,
            'steps' => $data['steps'],
        ]);

        return response()->json($this->transform($scene->refresh()));
    }

    public function destroy(string $slug): Response
    {
        $this->findBySlug($slug)->delete();

        return response()->noContent();
    }

    /**
     * Publish a play intent on scenehub/play. Body optional: {"preview": true|false}.
     */
    public function play(Request $request, string $slug): JsonResponse
    {
        $scene = $this->findBySlug($slug);

        $validated = $request->validate([
            'preview' => ['sometimes', 'boolean'],
        ]);

        return $this->publishIntent($this->publisher, 'scenehub/play', [
            'scene' => $scene->name,
            'preview' => (bool) ($validated['preview'] ?? false),
        ]);
    }

    protected function findBySlug(string $slug): Scene
    {
        return Scene::where('slug', $slug)->firstOrFail();
    }

    protected function transform(Scene $scene): array
    {
        return [
            'id' => $scene->id,
            'name' => $scene->name,
            'slug' => $scene->slug,
            'description' => $scene->description,
            'steps' => $scene->steps,
            'updated_at' => $scene->updated_at,
        ];
    }
}
