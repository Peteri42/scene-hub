<?php

use Illuminate\Foundation\Testing\RefreshDatabase;

uses(RefreshDatabase::class);

it('rejects invalid step payloads', function (array $steps, string $errorKey) {
    $this->postJson('/api/scenes', ['name' => 'Validation Probe', 'steps' => $steps])
        ->assertStatus(422)
        ->assertJsonValidationErrors($errorKey);
})->with([
    'empty steps' => [[], 'steps'],
    'more than 20 steps' => [array_fill(0, 21, ['target' => 'all', 'state' => 'ON']), 'steps'],
    'step is not an object' => [['oops'], 'steps.0.target'],
    'missing target' => [[['brightness' => 100]], 'steps.0.target'],
    'invalid target' => [[['target' => 'bulb_4', 'state' => 'ON']], 'steps.0.target'],
    'invalid state' => [[['target' => 'all', 'state' => 'dim']], 'steps.0.state'],
    'brightness zero' => [[['target' => 'all', 'brightness' => 0]], 'steps.0.brightness'],
    'brightness above 254' => [[['target' => 'all', 'brightness' => 255]], 'steps.0.brightness'],
    'brightness not integer' => [[['target' => 'all', 'brightness' => 100.5]], 'steps.0.brightness'],
    'color_temp below 153' => [[['target' => 'all', 'color_temp' => 152]], 'steps.0.color_temp'],
    'color_temp above 500' => [[['target' => 'all', 'color_temp' => 501]], 'steps.0.color_temp'],
    'color channel above 255' => [[['target' => 'all', 'color' => ['r' => 256, 'g' => 0, 'b' => 0]]], 'steps.0.color.r'],
    'color channel below 0' => [[['target' => 'all', 'color' => ['r' => 0, 'g' => -1, 'b' => 0]]], 'steps.0.color.g'],
    'color missing blue channel' => [[['target' => 'all', 'color' => ['r' => 1, 'g' => 2]]], 'steps.0.color.b'],
    'color unknown channel' => [[['target' => 'all', 'color' => ['r' => 0, 'g' => 0, 'b' => 0, 'w' => 0]]], 'steps.0.color'],
    'color together with color_temp' => [[['target' => 'all', 'color' => ['r' => 0, 'g' => 0, 'b' => 0], 'color_temp' => 200]], 'steps.0.color'],
    'transition above 60' => [[['target' => 'all', 'state' => 'ON', 'transition' => 60.5]], 'steps.0.transition'],
    'transition negative' => [[['target' => 'all', 'state' => 'ON', 'transition' => -0.5]], 'steps.0.transition'],
    'unknown key in step' => [[['target' => 'all', 'state' => 'ON', 'mode' => 'auto']], 'steps.0'],
    'step without any action field' => [[['target' => 'all', 'transition' => 5]], 'steps.0'],
]);

it('rejects a non-array steps field entirely', function () {
    $this->postJson('/api/scenes', ['name' => 'Scalar Steps', 'steps' => 'nope'])
        ->assertStatus(422)
        ->assertJsonValidationErrors(['steps']);
});

it('rejects an invalid description type', function () {
    $this->postJson('/api/scenes', [
        'name' => 'Bad Description',
        'description' => ['not', 'a', 'string'],
        'steps' => [['target' => 'all', 'state' => 'ON']],
    ])
        ->assertStatus(422)
        ->assertJsonValidationErrors(['description']);
});
