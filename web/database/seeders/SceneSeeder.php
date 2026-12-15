<?php

namespace Database\Seeders;

use App\Models\Scene;
use Illuminate\Database\Seeder;

class SceneSeeder extends Seeder
{
    public function run(): void
    {
        $scenes = [
            [
                'name' => 'relax',
                'description' => 'Warm, dim glow for winding down in the evening.',
                'steps' => [
                    ['target' => 'all', 'state' => 'ON', 'brightness' => 60, 'color_temp' => 450, 'transition' => 6],
                ],
            ],
            [
                'name' => 'focus',
                'description' => 'Bright neutral light for desk work.',
                'steps' => [
                    ['target' => 'all', 'state' => 'ON', 'brightness' => 220, 'color_temp' => 220, 'transition' => 3],
                ],
            ],
            [
                'name' => 'movie',
                'description' => 'Dark room with a soft warm accent behind the TV.',
                'steps' => [
                    ['target' => 'bulb_1', 'state' => 'OFF', 'transition' => 2],
                    ['target' => 'bulb_2', 'state' => 'OFF', 'transition' => 2],
                    ['target' => 'bulb_3', 'state' => 'ON', 'brightness' => 40, 'color' => ['r' => 120, 'g' => 40, 'b' => 60], 'transition' => 4],
                ],
            ],
            [
                'name' => 'reading',
                'description' => 'Warm bright light on the floor lamp, rest off.',
                'steps' => [
                    ['target' => 'all', 'state' => 'OFF', 'transition' => 1],
                    ['target' => 'bulb_2', 'state' => 'ON', 'brightness' => 180, 'color_temp' => 330, 'transition' => 3],
                ],
            ],
        ];

        foreach ($scenes as $scene) {
            Scene::updateOrCreate(
                ['name' => $scene['name']],
                [
                    'slug' => Scene::uniqueSlugFromName($scene['name'], Scene::where('name', $scene['name'])->value('id')),
                    'description' => $scene['description'],
                    'steps' => $scene['steps'],
                ],
            );
        }
    }
}
