<?php

use App\Models\Scene;
use Illuminate\Foundation\Testing\RefreshDatabase;

uses(RefreshDatabase::class);

/**
 * Payload accepted by both POST and PUT /api/scenes*.
 */
function crudScenePayload(array $overrides = []): array
{
    return array_merge([
        'name' => 'Movie Night',
        'description' => 'Dim and cozy.',
        'steps' => [
            ['target' => 'all', 'state' => 'ON', 'brightness' => 200, 'color_temp' => 370, 'transition' => 1.5],
            ['target' => 'bulb_2', 'color' => ['r' => 255, 'g' => 128, 'b' => 0], 'transition' => 0],
        ],
    ], $overrides);
}

function crudExpectedScene(Scene|array $scene): array
{
    $scene = is_array($scene) ? $scene : $scene->toArray();

    return [
        'id' => $scene['id'],
        'name' => $scene['name'],
        'slug' => $scene['slug'],
        'description' => $scene['description'] ?? null,
        'updated_at' => $scene['updated_at'] ?? null,
    ];
}

it('returns an empty list initially', function () {
    $this->getJson('/api/scenes')
        ->assertOk()
        ->assertJson([]);
});

it('creates a scene and derives the slug from the name', function () {
    $this->postJson('/api/scenes', crudScenePayload())
        ->assertCreated()
        ->assertJsonStructure(['id', 'name', 'slug', 'description', 'steps', 'updated_at'])
        ->assertJson([
            'name' => 'Movie Night',
            'slug' => 'movie-night',
            'steps' => crudScenePayload()['steps'],
        ]);

    expect(Scene::count())->toBe(1);
});

it('lists created scenes', function () {
    $a = Scene::factory()->create();
    $b = Scene::factory()->create();

    $this->getJson('/api/scenes')
        ->assertOk()
        ->assertJson([
            crudExpectedScene($a),
            crudExpectedScene($b),
        ]);
});

it('shows a single scene by slug', function () {
    $scene = Scene::factory()->create([
        'name' => 'Reading Time',
        'slug' => 'reading-time',
    ]);

    $this->getJson('/api/scenes/reading-time')
        ->assertOk()
        ->assertJsonStructure(['id', 'name', 'slug', 'description', 'steps', 'updated_at'])
        ->assertJson(crudExpectedScene($scene));
});

it('returns 404 for an unknown slug on show, update and delete', function () {
    $this->getJson('/api/scenes/nope')->assertNotFound();
    $this->putJson('/api/scenes/nope', crudScenePayload(['name' => 'Whatever']))->assertNotFound();
    $this->deleteJson('/api/scenes/nope')->assertNotFound();
});

it('updates name, description and steps but keeps the slug', function () {
    $scene = Scene::factory()->create(['name' => 'Old Name', 'slug' => 'old-name']);

    $this->putJson('/api/scenes/old-name', crudScenePayload([
        'name' => 'New Name',
        'description' => 'Updated.',
    ]))
        ->assertOk()
        ->assertJson([
            'name' => 'New Name',
            'slug' => 'old-name',
            'description' => 'Updated.',
            'steps' => crudScenePayload()['steps'],
        ]);

    expect($scene->refresh()->name)->toBe('New Name');
});

it('deletes a scene', function () {
    Scene::factory()->create(['name' => 'Doomed', 'slug' => 'doomed']);

    $this->deleteJson('/api/scenes/doomed')->assertNoContent();

    expect(Scene::count())->toBe(0);
    $this->getJson('/api/scenes/doomed')->assertNotFound();
});

it('suffixes the slug when a different name collides on the same slug', function () {
    $this->postJson('/api/scenes', crudScenePayload(['name' => 'Movie Night']))->assertCreated();
    $second = $this->postJson('/api/scenes', crudScenePayload(['name' => 'Movie ~ Night']))->assertCreated();

    $second->assertJson(['slug' => 'movie-night-2']);
});

it('rejects a duplicate name', function () {
    Scene::factory()->create(['name' => 'Movie Night']);

    $this->postJson('/api/scenes', crudScenePayload())
        ->assertStatus(422)
        ->assertJsonValidationErrors(['name']);
});

it('accepts boundary values across the whole steps schema', function () {
    $this->postJson('/api/scenes', [
        'name' => 'Boundaries',
        'steps' => [
            ['target' => 'all', 'brightness' => 1, 'transition' => 60],
            ['target' => 'bulb_1', 'color_temp' => 153, 'transition' => 0],
            ['target' => 'bulb_2', 'color' => ['r' => 0, 'g' => 0, 'b' => 0]],
            ['target' => 'bulb_3', 'state' => 'OFF', 'brightness' => 254, 'transition' => 30.5],
            ['target' => 'bulb_1', 'color' => ['r' => 255, 'g' => 255, 'b' => 255], 'transition' => 0.5],
            ['target' => 'bulb_2', 'color_temp' => 500],
        ],
    ])->assertCreated();

    expect(Scene::count())->toBe(1);
});

it('rejects a name that is missing or too long', function () {
    $this->postJson('/api/scenes', ['steps' => [['target' => 'all', 'state' => 'ON']]])
        ->assertStatus(422)
        ->assertJsonValidationErrors(['name']);

    $this->postJson('/api/scenes', crudScenePayload(['name' => str_repeat('a', 256)]))
        ->assertStatus(422)
        ->assertJsonValidationErrors(['name']);
});
