<?php

use App\Models\Scene;
use Illuminate\Foundation\Testing\RefreshDatabase;

uses(RefreshDatabase::class);

it('publishes a play intent with preview defaulting to false', function () {
    Scene::factory()->create(['name' => 'relax', 'slug' => 'relax']);
    $fake = $this->fakePublisher();

    $this->postJson('/api/scenes/relax/play')
        ->assertOk()
        ->assertJson([
            'published' => [
                'topic' => 'scenehub/play',
                'payload' => ['scene' => 'relax', 'preview' => false],
            ],
        ]);

    expect($fake->published)->toBe([
        ['topic' => 'scenehub/play', 'payload' => ['scene' => 'relax', 'preview' => false], 'retain' => false],
    ]);
});

it('publishes a play intent with preview true', function () {
    Scene::factory()->create(['name' => 'focus', 'slug' => 'focus']);
    $fake = $this->fakePublisher();

    $this->postJson('/api/scenes/focus/play', ['preview' => true])
        ->assertOk()
        ->assertJson(['published' => ['payload' => ['scene' => 'focus', 'preview' => true]]]);

    expect($fake->published[0]['payload']['preview'])->toBeTrue();
});

it('rejects a non-boolean preview flag', function () {
    Scene::factory()->create(['name' => 'movie', 'slug' => 'movie']);
    $this->fakePublisher();

    $this->postJson('/api/scenes/movie/play', ['preview' => 'yes'])
        ->assertStatus(422)
        ->assertJsonValidationErrors(['preview']);
});

it('does not publish for an unknown scene slug', function () {
    $fake = $this->fakePublisher();

    $this->postJson('/api/scenes/nope/play')->assertNotFound();

    expect($fake->published)->toBeEmpty();
});

it('returns 502 when the broker is unreachable on play', function () {
    Scene::factory()->create(['name' => 'reading', 'slug' => 'reading']);
    $fake = $this->fakePublisher();
    $fake->fail = true;

    $this->postJson('/api/scenes/reading/play')
        ->assertStatus(502)
        ->assertJson(['error' => 'mqtt_unreachable']);
});

it('publishes a stop intent for all lights', function () {
    $fake = $this->fakePublisher();

    $this->postJson('/api/stop', ['target' => 'all'])
        ->assertOk()
        ->assertJson([
            'published' => [
                'topic' => 'scenehub/stop',
                'payload' => ['target' => 'all'],
            ],
        ]);

    expect($fake->published)->toBe([
        ['topic' => 'scenehub/stop', 'payload' => ['target' => 'all'], 'retain' => false],
    ]);
});

it('rejects a stop without a target or with an unknown target', function () {
    $this->fakePublisher();

    $this->postJson('/api/stop', [])->assertStatus(422)->assertJsonValidationErrors(['target']);
    $this->postJson('/api/stop', ['target' => 'bulb_1'])->assertStatus(422)->assertJsonValidationErrors(['target']);
});

it('returns 502 when the broker is unreachable on stop', function () {
    $fake = $this->fakePublisher();
    $fake->fail = true;

    $this->postJson('/api/stop', ['target' => 'all'])
        ->assertStatus(502)
        ->assertJson(['error' => 'mqtt_unreachable']);
});
