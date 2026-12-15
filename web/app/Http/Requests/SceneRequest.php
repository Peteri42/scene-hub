<?php

namespace App\Http\Requests;

use App\Models\Scene;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Validator;

/**
 * Shared validation for POST /api/scenes and PUT /api/scenes/{slug}.
 *
 * Steps schema (strict — unknown keys inside a step are rejected):
 *   target       required, one of all|bulb_1|bulb_2|bulb_3
 *   state        optional, ON|OFF
 *   brightness   optional, int 1..254
 *   color_temp   optional, int 153..500 (mutually exclusive with color)
 *   color        optional, {r,g,b} each int 0..255 (mutually exclusive with color_temp)
 *   transition   optional, number 0..60 seconds
 *   at least one of state/brightness/color_temp/color per step
 */
class SceneRequest extends FormRequest
{
    public const TARGETS = ['all', 'bulb_1', 'bulb_2', 'bulb_3'];

    public const STEP_KEYS = ['target', 'state', 'brightness', 'color_temp', 'color', 'transition'];

    public const ACTION_KEYS = ['state', 'brightness', 'color_temp', 'color'];

    public function authorize(): bool
    {
        return true;
    }

    public function rules(): array
    {
        return [
            'name' => [
                'required', 'string', 'max:255',
                Rule::unique('scenes', 'name')->ignore($this->currentSceneId()),
            ],
            'description' => ['nullable', 'string', 'max:2000'],
            'steps' => ['required', 'array', 'min:1', 'max:20'],
            'steps.*.target' => ['required', 'string', 'in:'.implode(',', self::TARGETS)],
            'steps.*.state' => ['sometimes', 'string', 'in:ON,OFF'],
            'steps.*.brightness' => ['sometimes', 'integer', 'between:1,254'],
            'steps.*.color_temp' => ['sometimes', 'integer', 'between:153,500'],
            'steps.*.color' => ['sometimes', 'array'],
            'steps.*.color.r' => ['sometimes', 'integer', 'between:0,255'],
            'steps.*.color.g' => ['sometimes', 'integer', 'between:0,255'],
            'steps.*.color.b' => ['sometimes', 'integer', 'between:0,255'],
            'steps.*.transition' => ['sometimes', 'numeric', 'between:0,60'],
        ];
    }

    /**
     * Cross-field checks that Laravel rules cannot express with array wildcards:
     * unknown keys, at-least-one-action per step, color/color_temp exclusivity,
     * and the r/g/b shape of the color object.
     */
    public function withValidator(Validator $validator): void
    {
        $validator->after(function (Validator $validator) {
            $steps = $this->input('steps');

            if (! is_array($steps)) {
                return;
            }

            foreach ($steps as $i => $step) {
                if (! is_array($step)) {
                    continue; // "steps.$i" already failed the array rule
                }

                foreach (array_keys($step) as $key) {
                    if (! in_array($key, self::STEP_KEYS, true)) {
                        $validator->errors()->add("steps.$i", "The step object has an unknown key [$key].");
                    }
                }

                if (count(array_intersect_key($step, array_flip(self::ACTION_KEYS))) === 0) {
                    $validator->errors()->add(
                        "steps.$i",
                        'At least one of state, brightness, color_temp or color is required.',
                    );
                }

                if (array_key_exists('color', $step) && array_key_exists('color_temp', $step)) {
                    $validator->errors()->add("steps.$i.color", 'The color field cannot be used together with color_temp.');
                }

                if (array_key_exists('color', $step) && is_array($step['color'])) {
                    foreach (array_keys($step['color']) as $key) {
                        if (! in_array($key, ['r', 'g', 'b'], true)) {
                            $validator->errors()->add("steps.$i.color", "The color object has an unknown key [$key].");
                        }
                    }

                    foreach (['r', 'g', 'b'] as $channel) {
                        if (! array_key_exists($channel, $step['color'])) {
                            $validator->errors()->add("steps.$i.color.$channel", "The color field requires channel [$channel].");
                        }
                    }
                }
            }
        });
    }

    /**
     * Id of the scene addressed by the {slug} route param, if any (for unique-ignore).
     */
    protected function currentSceneId(): ?int
    {
        $slug = $this->route('slug');

        return $slug === null ? null : Scene::where('slug', $slug)->value('id');
    }
}
