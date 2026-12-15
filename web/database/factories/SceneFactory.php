<?php

namespace Database\Factories;

use App\Models\Scene;
use Illuminate\Database\Eloquent\Factories\Factory;

/**
 * @extends Factory<Scene>
 */
class SceneFactory extends Factory
{
    protected $model = Scene::class;

    public function definition(): array
    {
        $name = ucfirst(fake()->unique()->words(2, true));

        return [
            'name' => $name,
            'slug' => Scene::uniqueSlugFromName($name),
            'description' => fake()->optional()->sentence(),
            'steps' => [
                ['target' => 'all', 'state' => 'ON', 'brightness' => 128],
            ],
        ];
    }
}
